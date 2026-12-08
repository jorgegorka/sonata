//! The end of a delivery's turn on its project's branch, the PM's Keep and Discard of the changes a delivery left
//! there, a new branch for the project, and what startup puts right (`docs/development/project-branch.md` §3.5,
//! §3.8 to §3.12).
use super::*;
use crate::store::{BranchRetire, TurnDecision, TurnEnd, TurnToEnd};

/// Where Discard keeps the commit a delivery stopped at before it takes the delivery's changes off the branch.
const DISCARDED: &str = "refs/sonata/discarded";
/// Why a branch that an earlier run claimed and did not finish making failed.
const STOPPED_MAKING: &str = "Sonata stopped while it made this branch";
/// The outcome of a root task that succeeded.
const SUCCEEDED: &str = "succeeded";

impl Engine {
    /// Ends the turns of the deliveries that are over (`Store::turns_to_end`), in every project and in the order
    /// they were asked for, so the next delivery of each project can take its turn (`end_delivery_turn`). Whether one
    /// ended.
    pub(super) fn end_turns(&self, kept: &[String]) -> Result<bool> {
        let mut ended = false;
        for due in self.store.turns_to_end(&stamp(self.now_utc()), kept)? {
            ended |= self.for_project(&due.turn.project_id)?.end_delivery_turn(&due)?;
        }
        Ok(ended)
    }

    /// Ends the turn `due`. A turn with no branch, with copies off or adopted at the upgrade, ends `done` and runs no
    /// Git. A turn on a branch that is still being made waits. A turn on the project's branch ends once the branch is
    /// handed on clean (`hand_on`): `done`, or `held` for the PM, which its delivery's chat is told. A turn whose end
    /// fails stays on, with the error, and no pass tries it again before a wait that doubles with each failure in a
    /// row (`retry_delay`): the line waits, and says why. Whether the turn ended.
    fn end_delivery_turn(&self, due: &TurnToEnd) -> Result<bool> {
        let turn = &due.turn;
        let task = turn.work_item_id.as_str();
        let branch = turn.branch_id.as_deref().map(|id| self.store.project_branch(id)).transpose()?.flatten();
        let end = match branch {
            None => Ok(TurnEnd { hold: None, end_sha: None, commits: None, leftovers: None }),
            Some(branch) if branch.status == BranchStatus::Creating => return Ok(false),
            Some(branch) if branch.status == BranchStatus::Ready => self.hand_on(&branch, due),
            Some(branch) => {
                tracing::warn!(task, branch = %branch.branch, status = branch.status.as_str(), "the delivery's turn ends on a branch that is no longer in use; Sonata leaves it as it is");
                Ok(TurnEnd { hold: None, end_sha: None, commits: None, leftovers: None })
            }
        };
        let end = match end {
            Ok(end) => end,
            Err(error) => {
                let attempts = turn.attempts + 1;
                let retry_at = stamp(self.now_utc() + retry_delay(attempts));
                tracing::warn!(task, %error, attempts, %retry_at, "could not end the delivery's turn on the project's branch; later deliveries wait, and a pass tries again after retry_at");
                self.store.turn_end_error(task, &error, &retry_at)?;
                return Ok(false);
            }
        };
        self.store.turn_ended(task, &end, &stamp(self.now_utc()))?;
        match end.hold {
            Some(hold) => {
                tracing::info!(task, hold = hold.as_str(), end = ?end.end_sha, commits = ?end.commits, "the delivery's changes wait for the PM to keep or discard them");
                self.tell_delivery(task, DELIVERY_HELD);
            }
            None => {
                tracing::info!(task, end = ?end.end_sha, commits = ?end.commits, "the delivery handed the project's branch on")
            }
        }
        Ok(true)
    }

    /// Hands the project's branch on after the turn of the delivery `due`. Nothing runs before its folders are shown
    /// to be Sonata's own (`branch_folders`) and Git lists the worktree. A submodule or a repository in the worktree
    /// with work Sonata can't save keeps it as it is (`repositories_with_work`). Otherwise the programs the bots left
    /// running are stopped, the uncommitted work, and the commits of a HEAD the bots left off the branch, are saved
    /// under `refs/sonata/leftovers/<task>`, and the worktree is put back on the branch, as its tip has it, with its
    /// ignored files kept. Where the branch ends, how many commits the delivery added, and whether it still holds the
    /// commit the delivery started from, are read before the put-back, so that a pass that tries again reads the same,
    /// and the ref is recorded on the turn, so that a pass that tries again after a put-back that failed part-way
    /// keeps the ref as it is. The delivery's own folder goes last. A worktree whose folder is gone is read in the
    /// repository, and nothing else runs on it: HEAD counts as off the branch, and the ref as saved, when an earlier
    /// pass that failed later found or saved them. Done when the delivery succeeded on the branch, or left it where it
    /// started; otherwise held: as `rewritten` when the start is no longer below the tip, `moved` when HEAD was left
    /// off the branch, and else `unfinished`. Err with why it can't be handed on now.
    fn hand_on(&self, branch: &ProjectBranch, due: &TurnToEnd) -> std::result::Result<TurnEnd, String> {
        let task = due.turn.work_item_id.as_str();
        let folders = self.branch_folders(branch, task)?;
        let repository = Path::new(&branch.repository);
        if !repository.is_dir() {
            return Err(format!("the repository is no longer at {}", branch.repository));
        }
        let worktrees = self.worktrees(repository).map_err(|e| e.to_string())?;
        let listed = worktrees.iter().any(|(listed, _)| same_folder(listed, &folders.code));
        let gone = missing(&folders.code);
        if !listed && !gone {
            return Err(format!("Git no longer lists {} as a worktree of {}", branch.path, branch.repository));
        }
        if !gone {
            let held =
                self.repositories_with_work(due.turn.start_sha.as_deref().unwrap_or(&branch.base_sha), &folders)?;
            if !held.is_empty() {
                return Err(format!(
                    "a submodule or a repository inside the project's branch holds work that Sonata can't save: {}",
                    held.join(", ")
                ));
            }
        }
        self.stop_programs(&branch.project_id, Some(task), &folders.watched());
        // Git reads the worktree, where it looks for no repository around it, or the repository once it is gone.
        let ceiling = text(&folders.ceiling)?;
        let (dir, env): (&Path, Vec<(&str, &str)>) = match gone {
            true => (repository, vec![]),
            false => (&folders.code, vec![("GIT_CEILING_DIRECTORIES", ceiling)]),
        };
        let read = |args: &[&str]| self.git_with(dir, args, &env, git::TIMEOUT);
        let reference = format!("refs/heads/{}", branch.branch);
        let (moved, leftovers) = match gone {
            true => {
                tracing::warn!(task, branch = %branch.path, "the folder of the project's branch is gone; Sonata reads the branch in the repository");
                // What an earlier pass found before the folder went still holds: HEAD off the branch, and its ref.
                let saved = format!("{LEFTOVERS}/{task}");
                let earlier = read(&["rev-parse", "--verify", "--quiet", &saved]).is_ok();
                (due.turn.hold == Some(TurnHold::Moved), earlier.then_some(saved))
            }
            false => {
                // The scratch index goes in the delivery's folder, made again if something removed it.
                if missing(&folders.task) {
                    new_folder(&folders.task)?;
                }
                self.save_turn_leftovers(&folders, &reference, due, &read)?
            }
        };
        let end = match read(&["rev-parse", "--verify", "--quiet", &format!("{reference}^{{commit}}")]) {
            Ok(end) if !end.trim().is_empty() => end.trim().to_string(),
            Ok(_) | Err(GitError::Failed { .. }) => {
                return Err(format!("the branch {} is no longer in {}", branch.branch, branch.repository))
            }
            Err(error) => return Err(error.to_string()),
        };
        let start = due.turn.start_sha.clone().unwrap_or_else(|| end.clone());
        let below = start == end
            || git::is_ancestor(self.command_path().as_deref(), dir, &env, &start, &end).map_err(|e| e.to_string())?;
        let counted = read(&["rev-list", "--count", &format!("{start}..{end}")]).map_err(|e| e.to_string())?;
        let commits = counted.trim().parse::<u32>().map_err(|_| format!("git rev-list counted {}", counted.trim()))?;
        if !gone {
            if let Some(saved) = &leftovers {
                self.store.turn_saved(task, saved).map_err(|e| e.to_string())?;
            }
            self.put_back(&folders, &branch.branch, moved, ceiling)?;
        }
        remove_folder(&folders.task)?;
        let succeeded = due.outcome.as_deref() == Some(SUCCEEDED);
        let hold = match () {
            _ if !moved && start == end => None,
            _ if !below => Some(TurnHold::Rewritten),
            _ if moved => Some(TurnHold::Moved),
            _ if succeeded => None,
            _ => Some(TurnHold::Unfinished),
        };
        Ok(TurnEnd { hold, end_sha: Some(end), commits: Some(commits), leftovers })
    }

    /// Saves what the delivery `due` left in the worktree of the project's branch that the branch doesn't hold, under
    /// `refs/sonata/leftovers/<task>`: its uncommitted work, as a commit on top of HEAD (`write_leftovers`), and HEAD
    /// itself when the bots left it off the branch, `reference`, so its commits are kept too. That HEAD was off is
    /// recorded on the turn before the worktree is put back (`Store::turn_moved`), so a pass that tries again after an
    /// earlier one put HEAD back on the branch and then failed still finds it, and saves nothing over that pass's ref.
    /// Once the turn records the ref (`Store::turn_saved`), an earlier pass began to put the worktree back, so its
    /// files are no longer what the delivery left: they are not saved again, and the ref keeps the files that pass
    /// saved. Whether HEAD was off the branch, and the ref, if anything was saved by this pass or an earlier one that
    /// failed later.
    fn save_turn_leftovers(
        &self,
        folders: &CopyFolders,
        reference: &str,
        due: &TurnToEnd,
        read: &dyn Fn(&[&str]) -> std::result::Result<String, GitError>,
    ) -> std::result::Result<(bool, Option<String>), String> {
        let on = match read(&["symbolic-ref", "-q", "HEAD"]) {
            Ok(on) => Some(on.trim().to_string()),
            Err(GitError::Failed { code: Some(1), .. }) => None,
            Err(error) => return Err(error.to_string()),
        };
        let moved = on.as_deref() != Some(reference);
        let saved = format!("{LEFTOVERS}/{}", due.turn.work_item_id);
        if !moved && due.turn.hold == Some(TurnHold::Moved) {
            // An earlier pass saved HEAD and the work, then checked the branch out: what is left, its ref holds.
            let earlier = read(&["rev-parse", "--verify", "--quiet", &saved]).is_ok();
            return Ok((true, earlier.then_some(saved)));
        }
        let mut wrote = due.turn.leftovers.is_none() && self.write_leftovers(folders, &saved, &due.title)?;
        if moved && !wrote {
            let head = read(&["rev-parse", "--verify", "HEAD"]).map_err(|e| e.to_string())?;
            let tip = read(&["rev-parse", "--verify", "--quiet", reference]).unwrap_or_default();
            if head.trim() != tip.trim() {
                self.point_leftovers(folders, &saved, head.trim(), &due.title)?;
                wrote = true;
            }
        }
        if moved {
            self.store.turn_moved(&due.turn.work_item_id).map_err(|e| e.to_string())?;
        }
        if wrote {
            tracing::info!(task = %due.turn.work_item_id, leftovers = %saved, moved, "saved what the delivery left in the worktree of the project's branch");
            return Ok((moved, Some(saved)));
        }
        let earlier = read(&["rev-parse", "--verify", "--quiet", &saved]).is_ok();
        Ok((moved, earlier.then_some(saved)))
    }

    /// Puts the worktree of the project's branch back on `branch` as its tip has it: checked out again if the bots
    /// left HEAD off it, its changes and the files Git doesn't track removed, and its ignored files kept. Git looks for
    /// no repository around the worktree, runs no hook, and leaves the submodules alone.
    fn put_back(
        &self,
        folders: &CopyFolders,
        branch: &str,
        moved: bool,
        ceiling: &str,
    ) -> std::result::Result<(), String> {
        let env = [("GIT_CEILING_DIRECTORIES", ceiling)];
        let run = |args: &[&str]| {
            let mut all = vec!["-c", "submodule.recurse=false"];
            all.extend_from_slice(args);
            self.git_with(&folders.code, &all, &env, git::CHECKOUT_TIMEOUT).map(drop).map_err(|e| e.to_string())
        };
        if moved {
            run(&["checkout", "--force", branch, "--"])?;
        }
        run(&["reset", "--hard"])?;
        run(&["clean", "-fd"])
    }

    /// Retires each project's branch that is `retiring` and due (`Store::branches_to_retire`), oldest first
    /// (`retire`). A branch that can't be retired now stays `retiring`, with the error, and no pass tries it again
    /// before a wait that doubles with each failure in a row; new deliveries don't wait for it. Whether one was
    /// retired.
    pub(super) fn retire_branches(&self) -> Result<bool> {
        let mut retired = false;
        for branch in self.store.branches_to_retire(&stamp(self.now_utc()))? {
            let engine = self.for_project(&branch.project_id)?;
            match engine.retire(&branch) {
                Ok(leftovers) => {
                    engine.store.branch_retired(&branch.id, leftovers.as_deref(), &stamp(self.now_utc()))?;
                    tracing::info!(project = %branch.project_id, branch = %branch.branch, ?leftovers, "retired the project's branch");
                    retired = true;
                }
                Err(error) => {
                    let attempts = branch.attempts + 1;
                    let retry_at = stamp(self.now_utc() + retry_delay(attempts));
                    tracing::warn!(project = %branch.project_id, branch = %branch.branch, %error, attempts, %retry_at, "could not retire the project's branch; a pass tries again after retry_at");
                    engine.store.branch_retire_error(&branch.id, &error, &retry_at)?;
                }
            }
        }
        Ok(retired)
    }

    /// Removes the worktree of the retiring `branch`, once its folders are shown to be Sonata's own: the programs the
    /// bots left running in it are stopped, telling the chat of its newest delivery, its uncommitted work is saved
    /// under `refs/sonata/leftovers/branch-<id>`, and Git's record of it and its folder go. The branch itself goes
    /// only if nothing was committed on it (`drop_at_base`). A worktree with work Sonata can't save stays, with nothing
    /// stopped or removed, as does one Git no longer knows. A folder that is gone leaves Git's record, as Sonata never
    /// prunes. The ref of the work it saved.
    fn retire(&self, branch: &ProjectBranch) -> std::result::Result<Option<String>, String> {
        let folders = self.branch_alone(branch)?;
        let repository = Path::new(&branch.repository);
        if !repository.is_dir() {
            return Err(format!("the repository is no longer at {}", branch.repository));
        }
        let worktrees = self.worktrees(repository).map_err(|e| e.to_string())?;
        let listed = worktrees.iter().any(|(listed, _)| same_folder(listed, &folders.code));
        let gone = missing(&folders.code);
        if !listed && !gone {
            return Err(format!("Git no longer lists {} as a worktree of {}", branch.path, branch.repository));
        }
        if listed && !gone {
            let held = self.repositories_with_work(&branch.base_sha, &folders)?;
            if !held.is_empty() {
                return Err(format!(
                    "the branch's folder is kept because a submodule or a repository inside it holds work that \
                     Sonata can't save: {}",
                    held.join(", ")
                ));
            }
        }
        let turns = self.store.delivery_turns().map_err(|e| e.to_string())?;
        let newest = turns.iter().rev().find(|turn| turn.branch_id.as_deref() == Some(branch.id.as_str()));
        self.stop_programs(&branch.project_id, newest.map(|turn| turn.work_item_id.as_str()), &[&folders.ceiling]);
        let mut leftovers = None;
        match (listed, gone) {
            (true, false) => {
                let reference = format!("{LEFTOVERS}/{BRANCH_FOLDER}{}", branch.id);
                if self.write_leftovers(&folders, &reference, &format!("the branch {}", branch.branch))? {
                    leftovers = Some(reference);
                }
                self.unregister(repository, &branch.path)?;
            }
            (true, true) => {
                tracing::warn!(branch = %branch.path, "the folder of the project's branch is gone; Git keeps its record until its own clean-up")
            }
            (false, _) => {}
        }
        remove_folder(&folders.ceiling)?;
        self.drop_at_base(repository, &branch.branch, &branch.base_sha, &folders.code)?;
        Ok(leftovers)
    }

    /// The folders of the project's `branch` alone, with no delivery's: its scratch indexes go in `branch-<id>`, beside
    /// the worktree.
    fn branch_alone(&self, branch: &ProjectBranch) -> std::result::Result<CopyFolders, String> {
        self.branch_folders(branch, &format!("{BRANCH_FOLDER}{}", branch.id))
    }

    /// Keeps the changes the held delivery `task` left on the project's branch: later deliveries build on them, and
    /// the next one starts at once. Runs no Git. Refused when they no longer wait for the PM, and once a Discard of
    /// them began (`Store::turn_discarding`): it may have moved the branch back, and only Discard goes on from there.
    pub fn keep_delivery_changes(&self, task: &str) -> Result<()> {
        let kept = {
            // Not while a Discard of the same delivery runs.
            let _pass = self.inner.tidying.lock().unwrap();
            let turn = self.store.delivery_turn(task)?.filter(|turn| turn.state == TurnState::Held);
            if turn.is_some_and(|turn| turn.discarded_ref.is_some()) {
                return Err(Refusal::DeliveryDiscardUnfinished.into());
            }
            self.store.decide_turn(task, &TurnDecision::Kept, &stamp(self.now_utc()))?
        };
        if !kept {
            return Err(Refusal::DeliveryTurnNotHeld.into());
        }
        tracing::info!(task, "kept the held delivery's changes on the project's branch");
        self.tell_delivery(task, DELIVERY_KEPT);
        self.emit_work_items();
        self.reconcile_work_items()
    }

    /// Takes the changes of the held delivery `task` off the project's branch (`discard`), off the async workers, as
    /// it runs Git, and starts the next delivery. A Discard that fails leaves them held, and the line waiting, and
    /// refuses with why.
    pub async fn discard_delivery_changes(&self, task: &str) -> Result<()> {
        let engine = self.clone();
        let owned = task.to_string();
        tokio::task::spawn_blocking(move || engine.discard(&owned))
            .await
            .map_err(|error| CoreError::Internal(format!("discarding stopped: {error}")))??;
        self.reconcile_work_items()
    }

    /// Moves the project's branch back to the commit the held delivery `task` started from, once its folders are
    /// shown to be Sonata's own and its tip is still where the delivery stopped: someone may have moved it since, and
    /// Sonata won't guess. The commit it stopped at is kept first, as `refs/sonata/discarded/<task>`, which is never
    /// overwritten, the turn records that ref (`Store::turn_discarding`), and the branch moves back only from that
    /// commit (compare-and-swap). A Discard that stopped after the branch moved back is finished: a tip at the start
    /// is left there when the turn records the ref, and only then. The worktree's files then follow the branch, its
    /// ignored files kept. The changes count as discarded, and the delivery's chat is told, only once the files
    /// followed: if they could not, the changes stay held, so that no later delivery starts on them, and only Discard
    /// goes on from there.
    fn discard(&self, task: &str) -> Result<()> {
        let _pass = self.inner.tidying.lock().unwrap();
        let turn = self.store.delivery_turn(task)?.filter(|turn| turn.state == TurnState::Held);
        let turn = turn.ok_or(Refusal::DeliveryTurnNotHeld)?;
        let failed = |error: String| CoreError::from(Refusal::DeliveryDiscardFailed { error });
        let branch = turn.branch_id.as_deref().map(|id| self.store.project_branch(id)).transpose()?.flatten();
        let branch = branch
            .filter(|branch| branch.status == BranchStatus::Ready)
            .ok_or_else(|| failed("the project's branch is no longer in use".into()))?;
        let (Some(start), Some(end)) = (turn.start_sha.as_deref(), turn.end_sha.as_deref()) else {
            return Err(failed("Sonata did not record where this delivery started and stopped".into()));
        };
        let folders = self.branch_folders(&branch, task).map_err(failed)?;
        let reference = format!("refs/heads/{}", branch.branch);
        let ceiling = text(&folders.ceiling).map_err(failed)?;
        let env = [("GIT_CEILING_DIRECTORIES", ceiling)];
        let run = |args: &[&str], timeout: Duration| {
            self.git_with(&folders.code, args, &env, timeout).map_err(|e| e.to_string())
        };
        let on = run(&["symbolic-ref", "-q", "HEAD"], git::TIMEOUT).unwrap_or_default();
        if missing(&folders.code) || on.trim() != reference {
            return Err(failed(format!("{} is no longer on the branch {}", branch.path, branch.branch)));
        }
        let saved = format!("{DISCARDED}/{task}");
        let tip = self.branch_tip(&branch.branch, &folders).map_err(failed)?;
        let moved_back = tip != end && tip == start && turn.discarded_ref.as_deref() == Some(saved.as_str());
        if tip != end && !moved_back {
            return Err(Refusal::DeliveryDiscardMoved.into());
        }
        if let Err(error) = run(&["update-ref", &saved, end, &"0".repeat(end.len())], git::TIMEOUT) {
            // Only a ref an earlier Discard of this delivery wrote, at the same commit, is used again.
            let earlier = run(&["rev-parse", "--verify", "--quiet", &saved], git::TIMEOUT).unwrap_or_default();
            if earlier.trim() != end {
                return Err(failed(error));
            }
        }
        if moved_back {
            tracing::info!(task, branch = %branch.branch, %start, discarded = %saved, "an earlier Discard moved the project's branch back and stopped; this one finishes it");
        } else {
            self.store.turn_discarding(task, &saved)?;
            run(&["update-ref", &reference, start, end], git::TIMEOUT).map_err(failed)?;
            tracing::info!(task, branch = %branch.branch, %start, discarded = %saved, "moved the project's branch back to where the delivery started");
        }
        if let Err(error) = self.put_back(&folders, &branch.branch, false, ceiling) {
            tracing::warn!(task, %error, "could not bring the files of the project's branch back to where the delivery started; its changes stay held until Discard finishes");
            // The card now reads a Discard that began.
            self.emit_work_items();
            return Err(failed(error));
        }
        self.store.decide_turn(task, &TurnDecision::Discarded { reference: saved }, &stamp(self.now_utc()))?;
        self.tell_delivery(task, DELIVERY_DISCARDED);
        self.emit_work_items();
        Ok(())
    }

    /// The PM leaves the project's branch `branch_id` for a new one: it is retired, and the next delivery starts a
    /// new branch from the base branch's tip. Refused while a delivery works on it or was running when it came, while
    /// a delivery's changes on it wait for Keep or Discard, and while Sonata updates its pull request. The branch's
    /// work stays: only a branch with nothing committed on it is deleted (`retire`).
    pub fn start_new_branch(&self, branch_id: &str) -> Result<()> {
        let current = self.store.project_branch(branch_id)?;
        if !current.is_some_and(|branch| matches!(branch.status, BranchStatus::Ready | BranchStatus::Creating)) {
            return Err(Refusal::ProjectBranchNone.into());
        }
        if self.inner.publishing.lock().unwrap().contains(&format!("branch:{branch_id}")) {
            return Err(Refusal::ProjectBranchPublishing.into());
        }
        match self.store.retire_branch(branch_id)? {
            BranchRetire::Retiring => {}
            BranchRetire::Busy(task) => return Err(Refusal::ProjectBranchBusy { task: self.task_title(&task)? }.into()),
            BranchRetire::Held(task) => return Err(Refusal::ProjectBranchHeld { task: self.task_title(&task)? }.into()),
            BranchRetire::NotCurrent => return Err(Refusal::ProjectBranchNone.into()),
        }
        tracing::info!(branch = branch_id, "the PM started a new branch; the project's branch retires");
        self.emit_work_items();
        self.tidy_copies_after("a new branch");
        Ok(())
    }

    /// The title of the task `task`, on one line, as a refusal names it.
    fn task_title(&self, task: &str) -> Result<String> {
        let item = self.store.list_work_items()?.into_iter().find(|item| item.id == task);
        Ok(flat(&item.map_or_else(|| task.to_string(), |item| item.title)))
    }

    /// Sends the notice `code`, which has no params, to the chat of the delivery `task`, if it has one.
    fn tell_delivery(&self, task: &str, code: &str) {
        match self.store.delivery_chat(task) {
            Ok(Some(chat)) => self.notice(&chat, code, json!({})),
            Ok(None) => tracing::info!(task, code, "no notice: the delivery has no chat"),
            Err(error) => tracing::warn!(task, code, %error, "could not find the delivery's chat for a notice"),
        }
    }

    /// At startup: failed turn ends and retirements are tried again at once, and a ready branch that could not be
    /// used may be used again (`Store::retry_turns_now`). Each branch an earlier run claimed and did not finish making
    /// is undone and fails, and the delivery that was making it goes back to the head of the line, so it makes a new
    /// one at its start. Then the deliveries that were running when the project's branch came hold the line until
    /// they end (`adopt_running_deliveries`). A branch this run is making is left alone.
    pub(crate) fn recover_branches(&self) -> Result<()> {
        self.store.retry_turns_now()?;
        let started = self.started_at()?;
        for branch in self.store.branches_creating()?.into_iter().filter(|branch| branch.created_at < started) {
            self.for_project(&branch.project_id)?.undo_stopped_branch(&branch)?;
        }
        self.adopt_running_deliveries()
    }

    /// Undoes the branch `branch` an earlier run did not finish making (`undo_branch`), once its folders are shown to
    /// be Sonata's own, records it failed, and gives back the turn of the delivery that was making it, which keeps its
    /// place in the line.
    fn undo_stopped_branch(&self, branch: &ProjectBranch) -> Result<()> {
        match self.branch_alone(branch) {
            Ok(folders) => self.undo_branch(branch, &folders),
            Err(error) => {
                tracing::warn!(branch = %branch.path, %error, "left the folders of a branch Sonata stopped making")
            }
        }
        self.store.branch_failed(&branch.id, STOPPED_MAKING)?;
        let turns = self.store.delivery_turns()?;
        let making = turns
            .iter()
            .find(|turn| turn.branch_id.as_deref() == Some(branch.id.as_str()) && turn.state == TurnState::Holding);
        if let Some(turn) = making {
            self.store.give_back_turn(&turn.work_item_id)?;
        }
        tracing::info!(project = %branch.project_id, branch = %branch.path, "undid a project's branch that a crash left half made");
        Ok(())
    }

    /// Gives an `adopted` turn, with no branch, to each delivery that was running when the project's branch came, the
    /// setup check aside (`Store::adopt_deliveries`): it goes on in the copy it has, or in the repository, and no new
    /// delivery of its project takes the turn before it ends. Runs no Git.
    fn adopt_running_deliveries(&self) -> Result<()> {
        let mut settings = HashMap::new();
        let mut roots = Vec::new();
        let items = self.store.unscoped().list_work_items()?;
        for item in items.iter().filter(|item| item.parent_id.is_none() && item.state != "pending") {
            let Some(root) = self.store.root_task(&item.id)? else { continue };
            if !settings.contains_key(&root.project_id) {
                let saved = self.store.scoped(&root.project_id).delivery_settings()?;
                settings.insert(root.project_id.clone(), saved);
            }
            let Some(Some(saved)) = settings.get(&root.project_id) else { continue };
            if self.delivers(&root, saved)? && !self.is_setup_check(&root)? {
                roots.push(root.id);
            }
        }
        let adopted = self.store.adopt_deliveries(&roots, &stamp(self.now_utc()))?;
        if adopted != 0 {
            tracing::info!(
                adopted,
                "deliveries that were running when the project's branch came hold the line until they end"
            );
        }
        Ok(())
    }
}
