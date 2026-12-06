//! Test-first proof of a defect (compounding.md §2.4): what the engine reads for a step that proves one, and records
//! beside the stamp of the step's receipt.
use bridge_proto::receipt::Verdict;

use super::git;
use super::*;
use crate::receipts::{ProofStamp, RecordedReceipt};
use crate::workflow::gates::{self, Confirms};

impl Engine {
    /// The latest proof that a test fails first in `run`, among `visits` (the run's, in order), or among the visits of
    /// the step `step_id` only, when given: the proof Sonata recorded beside the stamp of a passed receipt at a step
    /// whose test fails first (`gates::fails_first`). None when no such step passed yet.
    pub(super) fn latest_proof(
        &self,
        run: &WorkflowRun,
        visits: &[Visit],
        step_id: Option<&str>,
    ) -> Result<Option<ProofStamp>> {
        let proving = |v: &&Visit| {
            v.verdict == Some(Verdict::Passed)
                && step_id.is_none_or(|id| v.step_id == id)
                && crate::workflow::step(&run.def, &v.step_id).and_then(gates::proves) == Some(Proof::FailsFirst)
        };
        for visit in visits.iter().rev().filter(proving) {
            let (Some(result), Some(session)) = (visit.result_message.as_deref(), visit.session_id.as_deref()) else {
                continue;
            };
            let Some(message) = self.store.get_message(result)? else { continue };
            let own = message.receipts.into_iter().rev().filter(|r| r.session_id == session);
            let proof = own.filter_map(|r| r.stamp.and_then(|stamp| stamp.proof)).next();
            if let Some(proof) = proof.filter(|proof| proof.proves == Proof::FailsFirst) {
                return Ok(Some(proof));
            }
        }
        Ok(None)
    }

    /// The rule of `step` of `run` for a passed verdict that proves a defect, held against `receipt`, the step's own
    /// receipt as Sonata stamped it: its test fails first (`gates::fails_first`) or passes after the fix
    /// (`gates::passes_after`). Ok(Ok(proof)): what Sonata records beside the stamp. Ok(Err(refusal)): the English
    /// refusal; the result is not recorded. Nothing to hold for a step that proves nothing.
    pub(super) fn proof(
        &self,
        run: &WorkflowRun,
        step: &Step,
        receipt: Option<&RecordedReceipt>,
    ) -> Result<std::result::Result<Option<ProofStamp>, String>> {
        let Some(proves) = gates::proves(step) else { return Ok(Ok(None)) };
        let visits = self.store.run_visits(&run.id)?;
        let part_start = self.store.part_started_from(&run.id)?;
        match proves {
            Proof::FailsFirst => {
                let setup = self.setup_record()?;
                // The checker of a loop confirms its maker's latest proof.
                let maker = step.review.as_ref().and_then(|r| crate::workflow::step(&run.def, &r.maker));
                let made = maker.map(|maker| self.latest_proof(run, &visits, Some(&maker.id))).transpose()?.flatten();
                let confirms = maker.map(|maker| Confirms { maker, proof: made.as_ref() });
                Ok(gates::fails_first(step, receipt, &setup, part_start.as_deref(), confirms).map(Some))
            }
            Proof::PassesAfter => {
                let proof = self.latest_proof(run, &visits, None)?;
                let copy = self.run_copy_git(&run.id)?;
                let ancestor = |ancestor: &str, head: &str| match &copy {
                    Some((code, ceiling)) => {
                        let env = [("GIT_CEILING_DIRECTORIES", ceiling.as_str())];
                        git::is_ancestor(self.command_path().as_deref(), code, &env, ancestor, head)
                            .map_err(|e| e.to_string())
                    }
                    None => Err("the delivery's copy of the code is gone".to_string()),
                };
                let mut proved = match gates::passes_after(receipt, proof.as_ref(), ancestor) {
                    Ok(proved) => proved,
                    Err(refusal) => return Ok(Err(refusal)),
                };
                // The base the copy started from, or the part's start: the proof's commits run from it to the test's.
                let base =
                    receipt.and_then(|r| r.stamp.as_ref()).and_then(|s| s.candidate.as_ref()).map(|c| &c.base_sha);
                if let (Some((code, ceiling)), Some(start), Some(head)) =
                    (&copy, part_start.as_ref().or(base), proved.passes_at.as_deref())
                {
                    proved.changed_again = self.changed_again(code, ceiling, start, &proved.failed_at, head);
                }
                Ok(Ok(Some(proved)))
            }
        }
    }

    /// The files the commits from `start` to `failed_at` changed that the commits from `failed_at` to `head` changed
    /// again, read in the copy `code`: the fix also changed the test. Nothing when Git fails, which is logged; a proof
    /// is not refused for it.
    fn changed_again(&self, code: &Path, ceiling: &str, start: &str, failed_at: &str, head: &str) -> Vec<String> {
        let env = [("GIT_CEILING_DIRECTORIES", ceiling)];
        let changed = |from: &str, to: &str| git::changed_files(self.command_path().as_deref(), code, &env, from, to);
        match (changed(start, failed_at), changed(failed_at, head)) {
            (Ok(test), Ok(fix)) => fix.into_iter().filter(|file| test.contains(file)).collect(),
            (Err(error), _) | (_, Err(error)) => {
                tracing::warn!(%error, "could not read which files the fix changed again; the proof records none");
                Vec::new()
            }
        }
    }
}
