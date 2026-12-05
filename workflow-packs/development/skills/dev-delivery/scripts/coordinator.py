#!/usr/bin/env python3
"""Durable guardrails for the Dev coordinator; Sonata owns tasks and acceptance.

All JSON arguments are file paths. Run --help and read references/coordinator.md.
No network, package install, push, merge or release occurs in this helper.
"""
import argparse
import contextlib
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

STAGES = {
    "define_spec": "Dev: Define spec", "review_spec": "Dev: Review spec",
    "break_down_spec": "Dev: Break down spec", "implement_change": "Dev: Implement change",
    "review_change": "Dev: Review change", "verify_completion": "Dev: Verify completion",
    "prepare_pr": "Dev: Prepare PR", "deliver_batch": "Dev: Deliver batch",
}
REVIEWS = {"review_spec", "review_change", "verify_completion"}
WRITERS = {"define_spec", "implement_change"}
TERMINAL = {"succeeded", "failed", "cancelled", "blocked"}


class Blocked(Exception):
    pass


class AppRefusal(Blocked):
    pass


def require(condition, message):
    if not condition:
        raise Blocked(message)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def encoded(value):
    return (json.dumps(value, sort_keys=True, indent=2) + "\n").encode()


def read(path):
    return json.loads(Path(path).read_text())


def atomic(path, value):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    temp = path.with_suffix(path.suffix + ".tmp")
    with temp.open("wb") as handle:
        handle.write(encoded(value))
        handle.flush()
        os.fsync(handle.fileno())
    temp.replace(path)


def command(args, cwd=None, body=None):
    result = subprocess.run(args, cwd=cwd, input=body, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    require(result.returncode == 0, f"Command failed ({result.returncode}): {args!r}\n{result.stderr.decode(errors='replace')}")
    return result.stdout


def git(repo, *args):
    return command(["git", "-C", str(repo), *args])


def bridge(args, body=None):
    result = subprocess.run(["sbot", "orchestration", *args], input=encoded(body) if body is not None else None,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if result.returncode:
        error = AppRefusal if result.returncode == 3 else Blocked
        raise error(result.stderr.decode(errors="replace"))
    return json.loads(result.stdout)


def ancestor(repo, old, new):
    result = subprocess.run(["git", "-C", str(repo), "merge-base", "--is-ancestor", old, new], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    require(result.returncode in {0, 1}, "Cannot inspect candidate ancestry: " + result.stderr.decode(errors="replace"))
    return result.returncode == 0


def snapshot(repository):
    """Original tracked and nonignored files, index and HEAD, without following links."""
    names = git(repository, "ls-files", "-z", "--cached", "--others", "--exclude-standard").split(b"\0")
    files = {}
    for name in sorted(set(n for n in names if n)):
        relative = os.fsdecode(name)
        path = Path(repository) / relative
        if path.is_symlink():
            files[relative] = ["link", os.readlink(path)]
        elif path.is_file():
            files[relative] = ["file", digest(path.read_bytes()), path.stat().st_mode & 0o777]
        elif path.exists():
            files[relative] = ["directory"]
        else:
            files[relative] = ["absent"]
    return {"head": git(repository, "rev-parse", "HEAD").decode().strip(),
            "index": digest(git(repository, "ls-files", "--stage", "-z")), "files": files}


REQUIREMENT = re.compile(r"- \*\*(R[0-9][A-Za-z0-9]*):\*\*")
REQUIREMENT_LIKE = re.compile(r"\s*(?:[-*+]|\d+[.)])\s+(?:\*\*)?\s*[Rr][0-9]")


def requirement_ids(text):
    """IDs of `- **R1:** ...` lines under the exact Acceptance Criteria heading. tests/spec_requirements.json pins these rules."""
    lines = [line.removesuffix("\r") for line in text.split("\n")]
    start = next((n for n, line in enumerate(lines) if line.rstrip() == "## Acceptance Criteria"), None)
    if start is None:
        require(not any(re.fullmatch(r"##\s+acceptance criteria\s*", line, re.IGNORECASE) for line in lines),
                "Use the exact heading '## Acceptance Criteria' for the requirements section.")
        return []
    ids = []
    for number, line in enumerate(lines[start + 1:], start + 2):
        if line.startswith("## "):
            break
        match = REQUIREMENT.match(line)
        require(match or not REQUIREMENT_LIKE.match(line),
                f"Line {number} looks like a requirement but is not in the canonical form: {line!r}. Write it as '- **R1:** ...'.")
        if match:
            require(match.group(1) not in ids, f"Duplicate requirement ID {match.group(1)} on line {number}.")
            ids.append(match.group(1))
    return ids


def family(bot):
    fixed = {"claude": "anthropic", "codex": "openai", "grok": "xai"}
    if bot["provider"] in fixed:
        return fixed[bot["provider"]]
    model = (bot.get("model") or "").lower()
    vendor = model.split("/", 1)[0] if "/" in model else ""
    return {"anthropic": "anthropic", "openai": "openai", "xai": "xai", "google": "google"}.get(vendor)


VENDOR_MODEL = "set the model as vendor/model (anthropic/..., openai/..., xai/... or google/...)"


def describe(bot):
    return f"{bot['handle']} ({bot['provider']}, model {bot.get('model') or 'none'})"


def catalog_checks(catalog):
    bots = {b["id"]: b for b in catalog["bots"]}
    resolved = {}
    for stage, name in STAGES.items():
        matches = [w for w in catalog["workflows"] if w["name"] == name]
        require(len(matches) == 1, f"Required workflow missing or ambiguous: {name}. Import the complete pack under its original names.")
        flow = matches[0]
        require(len(flow["steps"]) == 1, f"Expected one stage step: {name}")
        step = flow["steps"][0]
        require(flow["start"] == step["id"] and not step["automatic_child_review"] and
                len(step["arrows"]) == 1 and step["arrows"][0]["to"] == "done" and not step["arrows"][0].get("outcome"), f"Stage must end unconditionally and preserve parent review: {name}")
        require(step["bot_id"] in bots, f"Missing assigned bot: {name}")
        resolved[stage] = bots[step["bot_id"]]
    problems = []
    # Final verification independently reviews the implementation too.
    for stage, writing_stage in (("review_spec", "define_spec"), ("review_change", "implement_change"), ("verify_completion", "implement_change")):
        writer, reviewer = resolved[writing_stage], resolved[stage]
        for name, bot in ((writing_stage, writer), (stage, reviewer)):
            if not family(bot):
                problems.append(f"Cannot identify the model vendor of {describe(bot)} for {STAGES[name]}. "
                                f"Use provider claude, codex or grok, or {VENDOR_MODEL}.")
        if family(writer) and family(writer) == family(reviewer):
            problems.append(f"{describe(writer)} for {STAGES[writing_stage]} and {describe(reviewer)} for {STAGES[stage]} are both "
                            f"{family(writer)}. Writer and reviewers must use different vendors. "
                            f"Change the reviewer's provider, or for other providers {VENDOR_MODEL}.")
    require(not problems, "\n".join(dict.fromkeys(problems)))
    return resolved


def unknown_task(key):
    return f"No task with key '{key}' in this batch; run inspect to list tasks."


def find_task(graph, key):
    found = next((t for t in graph["tasks"] if t["spec"]["key"] == key), None)
    require(found, unknown_task(key))
    return found


def review_key(scope, number):
    return f"review_{digest(scope.encode())}_r{number}"


def review_slot(tasks, scope, after=None):
    prefix = f"review_{digest(scope.encode())}_r"
    rounds = {}
    for task in tasks:
        key = task["spec"]["key"]
        if key.startswith(prefix):
            suffix = key[len(prefix):]
            require(suffix in {"1", "2", "3"}, "Invalid persisted review round; inspect the graph.")
            rounds[int(suffix)] = task
    require(set(rounds) == set(range(1, len(rounds) + 1)), "Review history is not contiguous.")
    if after is None:
        number = 1
    else:
        previous = next((n for n, t in rounds.items() if t["spec"]["key"] == after), None)
        require(previous is not None, "--after must name a persisted review in this exact scope.")
        require(rounds[previous]["state"] in TERMINAL, "Resolve the preceding review first.")
        number = previous + 1
    require(number <= 3, "Three review rounds exhausted. Ask the user; do not reset the scope or batch.")
    return review_key(scope, number), number, rounds.get(number)


class Coordinator:
    def __init__(self, path):
        self.path = Path(path).resolve()
        self.state = read(self.path) if self.path.exists() else None

    def save(self):
        atomic(self.path, self.state)

    def context(self, key):
        require(key in self.state["contexts"], unknown_task(key))
        return self.state["contexts"][key]

    def mutate(self, args, body, on_success=None):
        """on_success is {"key", "context", optional "head_sha"}: merged into contexts only when the engine applies the operation."""
        require(not self.state.get("pending"), "An operation is unresolved. Run recover before continuing.")
        self.state["pending"] = {"args": args, "body": body, "on_success": on_success}
        self.save()
        return self.recover()

    def recover(self, abandon=False, reference=None):
        pending = self.state.get("pending")
        require(pending is not None, "No unresolved operation.")
        if abandon:
            require(reference and reference.strip(), "Abandoning a refused operation needs the actual recovery decision reference.")
            args = pending["args"]
            key = args[args.index("--key") + 1]
            operation = f"start:{key}" if args[0] == "start" else f"update:{args[1]}:{key}"
            require(pending.get("last_error", {}).get("kind") == "refusal", "Only a definitive application refusal can be abandoned. Recover transport errors first.")
            observed = bridge(["lookup", "--key", operation])
            if pending.get("transport_uncertain") and not pending.get("uncertain_observed_instance"):
                pending["uncertain_observed_instance"] = observed["engine_instance"]
                self.save()
            require(not pending.get("transport_uncertain") or observed["engine_instance"] != pending["uncertain_observed_instance"], "An earlier transport failure may still be processing. Recover normally; abandoning it requires an observed engine restart and definitive refusal.")
            require(observed["applied"] is False, "Operation was applied or cannot be proven absent. Recover normally and inspect its result.")
            self.state.setdefault("recovery_decisions", []).append({"action": "abandon", "reference": reference, "operation": pending})
            if args[0] == "update" and key.startswith("dispatch-"):
                task_key = key.removeprefix("dispatch-")
                # Older helpers saved the context before sending it; it never reached the engine either.
                legacy = self.state["contexts"].pop(task_key, None)
                context = pending["on_success"]["context"] if pending.get("on_success") else legacy
                if context:
                    self.state.setdefault("abandoned_contexts", []).append({"key": task_key, "reference": reference, "context": context})
            self.state.pop("pending")
            self.save()
            return {"abandoned": operation, "reference": reference}
        try:
            result = bridge(pending["args"], pending["body"])
        except (Blocked, OSError, ValueError) as error:
            pending["last_error"] = {"kind": "refusal" if isinstance(error, AppRefusal) else "transport", "message": str(error)}
            if not isinstance(error, AppRefusal):
                pending["transport_uncertain"] = True
                pending["uncertain_observed_instance"] = None
                # Observe AFTER the uncertain send: a pre-send lookup can race
                # a restart and incorrectly suggest that this request is dead.
                args = pending["args"]
                key = args[args.index("--key") + 1]
                operation = f"start:{key}" if args[0] == "start" else f"update:{args[1]}:{key}"
                with contextlib.suppress(Blocked, OSError, ValueError, KeyError):
                    pending["uncertain_observed_instance"] = bridge(["lookup", "--key", operation])["engine_instance"]
            self.save()
            raise
        transition = pending.get("on_success")
        if transition:
            if "head_sha" in transition:
                self.state["head_sha"] = transition["head_sha"]
            self.state["contexts"].setdefault(transition["key"], {}).update(transition["context"])
        if pending["args"][0] == "start":
            self.state["orchestration_id"] = result["id"]
        self.state.pop("pending")
        self.save()
        return result

    def init(self, config):
        if self.state:
            require(self.state["config"] == config, "Existing batch has a different configuration; do not overwrite it.")
        else:
            require(all(Path(config[k]).is_absolute() for k in ("repository", "worktree", "evidence_dir")) and all(Path(x).is_absolute() for x in config.get("output_paths", [])), "Use absolute repository, worktree, evidence and output paths.")
            repo = Path(config["repository"]).resolve(strict=True)
            tree = Path(config["worktree"]).resolve()
            require(repo == Path(git(repo, "rev-parse", "--show-toplevel").decode().strip()).resolve(), "Repository must be its checkout root.")
            require(tree != repo and not tree.exists(), "Choose an unused dedicated worktree path.")
            require(re.fullmatch(r"[A-Za-z0-9_-]{1,50}", config["batch_id"]), "Use a stable simple batch ID.")
            require(config.get("commit_authorized") is True, "This pack requires authorization for local feature-branch commits.")
            require("test_environment" in config and "output_paths" in config, "Name the authorized test environment and disposable output paths.")
            for output in config["output_paths"]:
                output_path = Path(output).resolve()
                require(not output_path.is_relative_to(tree) and not output_path.is_relative_to(repo), "Disposable output paths must be outside both checkouts.")
            evidence = Path(config["evidence_dir"]).resolve()
            require(not evidence.is_relative_to(tree) and not evidence.is_relative_to(repo), "Evidence must live outside both checkouts.")
            require(not self.path.is_relative_to(tree) and not self.path.is_relative_to(repo), "Batch state must live outside both checkouts.")
            if tree.is_relative_to(repo):
                require(subprocess.run(["git", "-C", str(repo), "check-ignore", "-q", str(tree)]).returncode == 0,
                        "A worktree inside the original checkout must already be ignored.")
            catalog_checks(bridge(["catalog"]))
            base = git(repo, "rev-parse", "--verify", config.get("base_ref", "HEAD") + "^{commit}").decode().strip()
            self.state = {"version": 1, "config": config, "repository": str(repo), "worktree": str(tree),
                          "base_sha": base, "head_sha": base, "baseline": snapshot(repo), "created": False,
                          "approvals": {}, "contexts": {}, "orchestration_id": None}
            self.save()
        if not self.state["created"]:
            tree = Path(self.state["worktree"])
            if not tree.exists():
                git(self.state["repository"], "worktree", "add", "-b", config["branch"], str(tree), self.state["base_sha"])
            self.identity()
            self.state["created"] = True
            self.save()
        Path(config["evidence_dir"]).mkdir(parents=True, exist_ok=True)
        try:
            bridge(["track", "--state", str(self.path)])
        except (Blocked, OSError, ValueError) as error:
            return {**self.inspect(), "dashboard_tracking_error": f"The batch is ready, but it is not shown on the project Overview because "
                    f"tracking failed: {error}. Re-run the same init command to retry tracking; it reuses this state and worktree."}
        return self.inspect()

    def identity(self, allow_new_head=False):
        s, config = self.state, self.state["config"]
        require(snapshot(s["repository"]) == s["baseline"], "Original checkout changed. Stop and inspect; never revert user files.")
        tree = Path(s["worktree"])
        require(tree.resolve() == tree, "Worktree path changed.")
        require(Path(git(tree, "rev-parse", "--show-toplevel").decode().strip()).resolve() == tree, "Wrong worktree root.")
        common = lambda p: Path(git(p, "rev-parse", "--path-format=absolute", "--git-common-dir").decode().strip()).resolve()
        require(common(tree) == common(s["repository"]), "Worktree belongs to a different repository.")
        require(git(tree, "branch", "--show-current").decode().strip() == config["branch"], "Working branch changed.")
        require(not git(tree, "status", "--porcelain", "--untracked-files=all").strip(), "Candidate is dirty. Resolve it explicitly before dispatch or acceptance.")
        head = git(tree, "rev-parse", "HEAD").decode().strip()
        if allow_new_head:
            require(ancestor(tree, s["head_sha"], head), "Candidate history was rewritten; only forward adoption is allowed.")
        else:
            require(head == s["head_sha"], "Candidate changed outside an accepted writer result.")
        return {"repository": s["repository"], "worktree": s["worktree"], "branch": config["branch"],
                "base_sha": s["base_sha"], "head_sha": head, "dirty": False}

    def graph(self):
        require(not self.state.get("pending"), "Run recover for the unresolved operation first.")
        run_id = self.state.get("orchestration_id")
        return bridge(["show", run_id]) if run_id else {"tasks": [], "executions": [], "revision": 0}

    def inspect(self):
        result = {"state": self.state, "resume_policy": "Resume in the original owning Sonata conversation; the state file does not transfer ownership."}
        for name, action in [("graph", lambda: bridge(["show", self.state["orchestration_id"]]) if self.state.get("orchestration_id") else None), ("catalog", lambda: catalog_checks(bridge(["catalog"])) )]:
            try: result[name] = action()
            except Blocked as error: result[name + "_error"] = str(error)
        try: result["worktree_status"] = git(self.state["worktree"], "status", "--short").decode()
        except (Blocked, OSError) as error: result["worktree_status_error"] = str(error)
        return result

    def specs(self, requested, approved):
        specs = []
        tree = Path(self.state["worktree"])
        for spec_id in requested:
            require(re.fullmatch(r"[A-Za-z0-9_-]+", spec_id), "Invalid spec ID.")
            path = tree / ".sonata/specs" / (spec_id + ".md")
            require(path.resolve().is_relative_to(tree) and not path.is_symlink(), "Spec must be a regular file in the worktree.")
            data = path.read_bytes()
            relative = path.relative_to(tree).as_posix()
            require(git(tree, "show", f"HEAD:{relative}") == data, "Commit the exact spec before using it.")
            sha = digest(data)
            try: ids = requirement_ids(data.decode())
            except Blocked as error: raise Blocked(f"Spec {spec_id}: {error}") from None
            require(ids, f"Spec {spec_id} has no numbered requirements.")
            if approved:
                require(self.state["approvals"].get(spec_id, {}).get("sha256") == sha,
                        f"Spec {spec_id} changed or is unapproved. Obtain approval for this snapshot again.")
            specs.append({"id": spec_id, "file": str(path), "sha256": sha, "requirements": ids})
        return specs

    def approve(self, spec_id, reference, unreviewed=False):
        self.identity()
        require(reference.strip(), "Record the user's actual approval or prior delegated authority.")
        require(not any(t["state"] not in TERMINAL for t in self.graph()["tasks"]), "Resolve active children first.")
        spec = self.specs([spec_id], False)[0]
        if not unreviewed:
            reviews = [t for t in self.graph()["tasks"] if self.state["contexts"].get(t["spec"]["key"], {}).get("scope_key") == f"{self.state['config']['batch_id']}:spec:{spec_id}"]
            require(reviews and reviews[-1]["state"] == "succeeded", "Obtain an accepted spec review, or record explicit --unreviewed authority.")
            context = self.state["contexts"][reviews[-1]["spec"]["key"]]
            require(context.get("accepted_verdict") == "passed" and context["specs"][0]["sha256"] == spec["sha256"], "Spec review did not pass for this snapshot.")
        self.state["approvals"][spec_id] = {"sha256": spec["sha256"], "reference": reference, "unreviewed_authority": unreviewed}
        self.save()
        return self.state["approvals"][spec_id]

    def dispatch(self, request):
        s, config = self.state, self.state["config"]
        stage = request["stage"]
        require(stage in STAGES and stage != "deliver_batch" or stage == "qa_probe", "Invalid child stage.")
        require(request.get("title", "").strip() and request.get("instructions", "").strip() and request.get("acceptance_criteria") and all(isinstance(x, str) and x.strip() for x in request["acceptance_criteria"]), "Supply a title, instructions and nonempty acceptance criteria.")
        resolved = catalog_checks(bridge(["catalog"]))
        bot = resolved["verify_completion" if stage == "qa_probe" else stage]
        graph = self.graph()
        for prerequisite in request.get("depends_on", []):
            require(any(t["spec"]["key"] == prerequisite and t["state"] == "succeeded" for t in graph["tasks"]), "Every dependency must exist and have succeeded before serial dispatch.")
        scope, round_number = None, None
        if stage in REVIEWS:
            kind = {"review_spec": "spec", "review_change": "task", "verify_completion": "final"}[stage]
            scope_id = request.get("scope_id", "") if kind != "final" else "combined"
            require(scope_id and ":" not in scope_id, "Name the original spec/task scope ID.")
            if kind == "task":
                require(scope_id in s["contexts"] and s["contexts"][scope_id]["stage"] == "implement_change" and s["contexts"][scope_id].get("root_key") == scope_id, "Code review scope must name the original implementation root, never a correction.")
            scope = f"{config['batch_id']}:{kind}:{scope_id}"
            key, round_number, existing = review_slot(graph["tasks"], scope, request.get("after"))
        else:
            key = request["key"]
            require(re.fullmatch(r"[A-Za-z0-9_-]{1,64}", key) and not key.startswith("review_"), "Use a stable non-review task key.")
            existing = next((t for t in graph["tasks"] if t["spec"]["key"] == key), None)
        if key in s["contexts"]:
            require(s["contexts"][key]["request"] == request, "A task key cannot be reused for different instructions.")
            if existing and not existing["spec"].get("manual_start"):
                return {"resume": existing}
        require(all(t["state"] in TERMINAL or (t["spec"]["key"] == key and t["spec"].get("manual_start")) for t in graph["tasks"]), "The worktree is reserved by an unresolved child or parent review.")
        root_key = None
        if stage == "implement_change":
            correction = request.get("correction_of")
            if correction:
                require(correction in s["contexts"] and s["contexts"][correction].get("root_key") == correction, "correction_of must name the original implementation root.")
                root_key = correction
            else:
                # A context whose dispatch never reached the engine (only a held placeholder, or no task) is not a scope yet.
                dispatched = {t["spec"]["key"] for t in graph["tasks"] if not t["spec"].get("manual_start")}
                roots = [k for k, ctx in s["contexts"].items() if ctx.get("root_key") == k and k in dispatched]
                for root in roots:
                    scope = f"{config['batch_id']}:task:{root}"
                    reviews = [t for t in graph["tasks"] if s["contexts"].get(t["spec"]["key"], {}).get("scope_key") == scope]
                    require(reviews and reviews[-1]["state"] == "succeeded" and s["contexts"][reviews[-1]["spec"]["key"]].get("accepted_verdict") == "passed", "Resolve the existing implementation scope; corrections require correction_of and keep its budget.")
                root_key = key
        candidate = self.identity()
        specs = self.specs(request.get("specs", []), stage not in {"define_spec", "review_spec", "qa_probe"})
        require(specs or stage in {"define_spec", "qa_probe"}, "This stage needs spec snapshots.")
        requirements = request.get("requirements", [])
        known = {f"{sp['id']}:{r}" for sp in specs for r in sp["requirements"]}
        require(set(requirements) <= known, "Unknown requirement IDs.")
        if stage not in {"define_spec", "qa_probe"}:
            require(requirements, "Assign qualified requirement IDs.")
        if stage == "verify_completion":
            require(set(request.get("specs", [])) == set(s["approvals"]), "Final verification must include every approved spec in this batch.")
            require(set(requirements) == known, "Final verification must cover every requirement in the supplied specs.")
        if stage == "review_spec":
            require([sp["id"] for sp in specs] == [request["scope_id"]], "Design review scope must identify its single spec.")
        if stage == "implement_change" and config.get("qa_required"):
            probes = [t for t in graph["tasks"] if s["contexts"].get(t["spec"]["key"], {}).get("stage") == "qa_probe"]
            require(any(t["state"] == "succeeded" and s["contexts"][t["spec"]["key"]].get("accepted_verdict") == "passed" for t in probes), "Run and accept an actual QA capability probe before implementation.")
        executor = {"kind": "bot", "handle": bot["handle"]} if stage == "qa_probe" else {"kind": "workflow", "name": STAGES[stage]}
        if not s["orchestration_id"]:
            placeholder = {"key": key, "title": request["title"], "instructions": "Held for development context setup. Do not start manually.",
                           "acceptance_criteria": ["Wait for coordinator context"], "executor": executor, "depends_on": [], "files": [], "manual_start": True}
            graph = self.mutate(["start", "--key", "dev-" + config["batch_id"]], {"title": config["title"], "goal": config["goal"], "tasks": [placeholder]})
            existing = graph["tasks"][0]
        context = {"stage": stage, "mode": "coordinated", "batch_id": config["batch_id"], "orchestration_id": s["orchestration_id"],
                   "candidate": candidate, "evidence_dir": config["evidence_dir"], "test_environment": config["test_environment"],
                   "output_paths": config["output_paths"], "commit_authorized": True, "publication": config.get("publication"),
                   "specs": specs, "approvals": {sp["id"]: s["approvals"].get(sp["id"]) for sp in specs}, "requirements": requirements,
                   "scope_key": scope, "review_round": round_number, "executor": bot, "request": request, "root_key": root_key}
        attempt = 1 + sum(entry["key"] == key for entry in s.get("abandoned_contexts", []))
        context_path = self.path.parent / config["batch_id"] / (key + f".v{attempt}.context.json")
        if context_path.exists():
            require(read(context_path) == context, "An immutable dispatch context already differs.")
        else:
            atomic(context_path, context)
        context["context_sha256"] = digest(context_path.read_bytes())
        context["context_path"] = str(context_path)
        task = {"key": key, "title": request["title"], "executor": executor,
                "instructions": request["instructions"] + "\nRead the attached development context. Work only in " + s["worktree"] +
                " on branch " + config["branch"] + "; original repository " + s["repository"] + ".\nContext:\n" + encoded(read(context_path)).decode(),
                "acceptance_criteria": request["acceptance_criteria"] + ["Return a receipt for this exact context and attached evidence; " + ", ".join(requirements)],
                "depends_on": request.get("depends_on", []), "files": [str(context_path)] + [sp["file"] for sp in specs], "manual_start": False}
        # The context joins the batch state atomically with the engine applying this dispatch, never before.
        graph = self.mutate(["update", s["orchestration_id"], "--revision", str(graph["revision"]), "--key", "dispatch-" + key],
                            {"replace" if existing else "add": [task]}, {"key": key, "context": context})
        actual = self.graph()
        saved = next((t for t in actual["tasks"] if t["spec"]["key"] == key), None)
        require(saved and {k: v for k, v in saved["spec"].items() if k != "files"} == {k: v for k, v in task.items() if k != "files"}, "Task readback differs; inspect before continuing.")
        require([a.get("sha256") for a in saved["inputs"]] == [digest(Path(path).read_bytes()) for path in task["files"]], "Engine input snapshot readback differs.")
        return actual

    def verify(self, key):
        context = self.context(key)
        current = catalog_checks(bridge(["catalog"]))["verify_completion" if context["stage"] == "qa_probe" else context["stage"]]
        require(current == context["executor"], "Executor configuration changed since dispatch; inspect before accepting.")
        graph = self.graph()
        task = find_task(graph, key)
        require(task["state"] in {"awaiting_review", "succeeded"}, "Task has no reviewable result.")
        snapshots = {a["sha256"]: a for a in task["inputs"] if a.get("sha256")}
        require(context["context_sha256"] in snapshots, "Engine did not record the expected dispatch context.")
        for artifact in task["inputs"]:
            require(artifact.get("sha256") == digest(Path(artifact["path"]).read_bytes()), "Task input snapshot changed.")
        sessions = {task.get("session_id")}
        for execution in graph.get("executions", []):
            if execution["spec"]["key"] == key:
                sessions.update(execution["session_ids"])
        records = [r for r in task["receipts"] if r["session_id"] in sessions and r["bot_id"] == context["executor"]["id"] and r["report"]["stage"] == context["stage"]]
        require(len(records) == 1, "Expected one source receipt; missing or ambiguous evidence blocks acceptance.")
        record = records[0]
        report = record["report"]
        require((record["provider"], record.get("model")) == (context["executor"]["provider"], context["executor"].get("model")), "Executor model changed during the stage.")
        candidate = self.identity(allow_new_head=context["stage"] in WRITERS)
        require(report["candidate"] == candidate, "Receipt candidate does not match the canonical repository/worktree/branch/base/head.")
        if context["stage"] not in WRITERS:
            require(candidate == context["candidate"], "Read-only stage changed its candidate.")
        require(report.get("scope_key") == context["scope_key"] and report.get("review_round") == context["review_round"], "Receipt scope or round differs.")
        bindings = {a["reference"]: a["attachment"] for a in record["artifacts"]}
        for artifact in bindings.values():
            require(artifact.get("sha256") == digest(Path(artifact["path"]).read_bytes()), "Evidence snapshot changed or has no recorded hash.")
        reported_specs = {sp["id"]: sp["file"] for sp in report["specs"]}
        if context["stage"] == "define_spec":
            new_id = context["request"].get("spec_id")
            require(new_id and set(reported_specs) == {new_id}, "Define spec must return its new spec snapshot.")
            new_spec = self.specs([new_id], False)[0]
            require(bindings.get(reported_specs[new_id], {}).get("sha256") == new_spec["sha256"], "Draft evidence differs from the committed spec.")
        else:
            require(set(reported_specs) == {sp["id"] for sp in context["specs"]}, "Receipt spec set differs from dispatch.")
        for spec in context["specs"]:
            require(spec["sha256"] in snapshots, "Engine did not snapshot the expected spec.")
            require(digest(Path(spec["file"]).read_bytes()) == spec["sha256"], "Spec changed since dispatch; obtain approval again.")
            require(bindings.get(reported_specs.get(spec["id"]), {}).get("sha256") == spec["sha256"], "Receipt cites a different spec snapshot.")
        for entry in report["checks"] + report["coverage"]:
            for ref in entry["evidence"]:
                require(ref in bindings or ref.startswith(("https://", "http://")), "Unattached evidence reference.")
        if context["stage"] in {"qa_probe", "verify_completion"} and report["verdict"] == "passed":
            require(any(check["status"] == "passed" and any(ref in bindings for ref in check["evidence"]) for check in report["checks"]), "A passing probe/final verification needs observed checks backed by attached local evidence.")
        if context["stage"] == "verify_completion" and report["verdict"] == "passed":
            covered = {f"{c['spec_id']}:{c['requirement_id']}" for c in report["coverage"] if c["status"] == "passed" and c["evidence"]}
            require(set(context["requirements"]) <= covered and all(c["status"] == "passed" for c in report["checks"]), "Final receipt has incomplete requirements or skipped checks.")
        return {"task": key, "receipt": record, "candidate": candidate, "revision": graph["revision"]}

    def accept(self, key, explanation):
        require(explanation.strip(), "Parent acceptance needs an evidence-based explanation.")
        graph = self.graph()
        task = find_task(graph, key)
        if task["state"] == "succeeded":
            context = self.context(key)
            if not context.get("accepted_head"):
                lookup = bridge(["lookup", "--key", f"update:{self.state['orchestration_id']}:accept-{key}"])
                checked = self.verify(key)
                require(checked["receipt"]["report"]["verdict"] in {"passed", "changes_needed"}, "Observed acceptance has a blocked/failed receipt; inspect it.")
                context.update(accepted_head=checked["candidate"]["head_sha"], accepted_verdict=checked["receipt"]["report"]["verdict"], accepted_receipt=checked["receipt"]["id"])
                self.state["head_sha"] = checked["candidate"]["head_sha"]
                self.state.setdefault("recovery_decisions", []).append({"action": "observed_acceptance", "task": key, "review": task.get("review"), "helper_operation_applied": lookup["applied"]})
                self.save()
            return {"already_accepted": task}
        result = self.verify(key)
        verdict = result["receipt"]["report"]["verdict"]
        require(verdict in {"passed", "changes_needed"}, "Blocked/failed receipts require a parent decision, not automatic acceptance.")
        context = self.state["contexts"][key]
        transition = {"head_sha": result["candidate"]["head_sha"], "key": key,
                      "context": {"accepted_verdict": verdict, "accepted_receipt": result["receipt"]["id"], "accepted_head": result["candidate"]["head_sha"]}}
        return self.mutate(["update", self.state["orchestration_id"], "--revision", str(result["revision"]), "--key", "accept-" + key],
                           {"reviews": [{"task": key, "succeeded": True, "explanation": explanation + f" Receipt {result['receipt']['id']}; verdict {verdict}."}]}, transition)

    def reject(self, key, explanation):
        require(explanation.strip(), "Explain the rejection.")
        graph = self.graph()
        task = find_task(graph, key)
        require(task["state"] == "awaiting_review", "Only a completed execution awaiting review can be rejected.")
        return self.mutate(["update", graph["id"], "--revision", str(graph["revision"]), "--key", "reject-" + key],
                           {"reviews": [{"task": key, "succeeded": False, "explanation": explanation}]})

    def adopt_head(self, key, reference):
        require(reference.strip(), "Record the explicit recovery decision and reason to retain these changes.")
        require(self.context(key)["stage"] in WRITERS, "Only writer-stage candidates can be adopted. Preserve and resolve unexpected read-only-stage changes explicitly.")
        graph = self.graph()
        require(all(t["state"] in TERMINAL for t in graph["tasks"]), "Resolve all children before adopting a candidate.")
        task = find_task(graph, key)
        require(task["state"] in {"failed", "cancelled", "blocked"}, "Adoption is for an unsuccessful child, not acceptance.")
        candidate = self.identity(allow_new_head=True)
        self.state.setdefault("recovery_decisions", []).append({"action": "adopt_head", "task": key, "reference": reference, "previous_head": self.state["head_sha"], "candidate": candidate})
        self.state["head_sha"] = candidate["head_sha"]
        self.state["contexts"][key]["recovered_head"] = candidate["head_sha"]
        self.save()
        return candidate

    def authorize_publication(self, authorization):
        require(authorization.get("authorized") is True and authorization.get("approval_reference"), "Record actual publication authority.")
        require(not self.state.get("publication_state"), "A publication attempt already exists; reconcile it first.")
        self.state["publication_authorization"] = authorization
        self.save()
        return authorization

    def ready(self):
        graph = self.graph()
        require(graph["tasks"] and all(t["state"] in TERMINAL for t in graph["tasks"]), "Resolve every child and parent review first.")
        candidate = self.identity()
        contexts = self.state["contexts"]
        latest_review_head = self.state["base_sha"]
        for root in [k for k, ctx in contexts.items() if ctx.get("root_key") == k]:
            scope = f"{self.state['config']['batch_id']}:task:{root}"
            reviews = [t for t in graph["tasks"] if contexts.get(t["spec"]["key"], {}).get("scope_key") == scope]
            require(reviews and reviews[-1]["state"] == "succeeded", f"No accepted review for implementation scope {root}.")
            review = contexts[reviews[-1]["spec"]["key"]]
            require(review.get("accepted_verdict") == "passed", f"Latest review did not approve {root}.")
            heads = [ctx.get("recovered_head", ctx.get("accepted_head")) for ctx in contexts.values() if ctx.get("root_key") == root]
            for head in heads:
                require(head, f"Implementation scope {root} has an unresolved candidate.")
                require(ancestor(self.state["worktree"], head, review["accepted_head"]), f"Review for {root} predates a retained implementation/correction candidate.")
            require(ancestor(self.state["worktree"], review["accepted_head"], candidate["head_sha"]), "Reviewed candidate is not an ancestor of the final head.")
            if ancestor(self.state["worktree"], latest_review_head, review["accepted_head"]): latest_review_head = review["accepted_head"]
            else: require(ancestor(self.state["worktree"], review["accepted_head"], latest_review_head), "Reviewed heads are not on one history chain.")
        unreviewed = git(self.state["worktree"], "diff", "--no-renames", "--name-only", "-z", latest_review_head, candidate["head_sha"]).split(b"\0")
        require(all(not name or os.fsdecode(name).startswith(".sonata/specs/") for name in unreviewed), "Code changed after the latest accepted independent review; review the current candidate before completion.")
        finals = [t for t in graph["tasks"] if contexts.get(t["spec"]["key"], {}).get("stage") == "verify_completion"]
        require(finals and finals[-1]["state"] == "succeeded", "No accepted latest final verification.")
        checked = self.verify(finals[-1]["spec"]["key"])
        require(checked["receipt"]["report"]["verdict"] == "passed", "Final verification did not pass.")
        require({sp["id"]: sp["sha256"] for sp in contexts[checked["task"]]["specs"]} == {key: value["sha256"] for key, value in self.state["approvals"].items()}, "Final verification does not cover the current approved specs.")
        return {"ready": True, "candidate": candidate, "final_receipt": checked["receipt"], "graph_revision": graph["revision"]}



def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--state", type=Path, required=True)
    commands = parser.add_subparsers(dest="action", required=True)
    commands.add_parser("init").add_argument("config", type=Path)
    commands.add_parser("dispatch").add_argument("request", type=Path)
    commands.add_parser("inspect")
    recovery = commands.add_parser("recover")
    recovery.add_argument("--abandon", action="store_true")
    recovery.add_argument("--reference")
    commands.add_parser("ready")
    commands.add_parser("authorize-publication").add_argument("authorization", type=Path)
    adoption = commands.add_parser("adopt-head")
    adoption.add_argument("key")
    adoption.add_argument("--reference", required=True)
    rejection = commands.add_parser("reject")
    rejection.add_argument("key")
    rejection.add_argument("--explanation", required=True)
    commands.add_parser("verify").add_argument("key")
    approve = commands.add_parser("approve")
    approve.add_argument("spec_id")
    approve.add_argument("--reference", required=True)
    approve.add_argument("--unreviewed", action="store_true")
    accept = commands.add_parser("accept")
    accept.add_argument("key")
    accept.add_argument("--explanation", required=True)
    args = parser.parse_args()
    args.state.parent.mkdir(parents=True, exist_ok=True)
    try:
        with args.state.with_suffix(".lock").open("w") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise Blocked("Another coordinator command is running for this batch. Wait for it to finish, then retry.") from None
            coordinator = Coordinator(args.state)
            if args.action == "init": result = coordinator.init(read(args.config))
            else:
                require(coordinator.state and coordinator.state["created"], "Initialize the batch first.")
                if args.action == "dispatch": result = coordinator.dispatch(read(args.request))
                elif args.action == "approve": result = coordinator.approve(args.spec_id, args.reference, args.unreviewed)
                elif args.action == "accept": result = coordinator.accept(args.key, args.explanation)
                elif args.action == "verify": result = coordinator.verify(args.key)
                elif args.action == "recover": result = coordinator.recover(args.abandon, args.reference)
                elif args.action == "reject": result = coordinator.reject(args.key, args.explanation)
                elif args.action == "adopt-head": result = coordinator.adopt_head(args.key, args.reference)
                elif args.action == "ready": result = coordinator.ready()
                elif args.action == "authorize-publication": result = coordinator.authorize_publication(read(args.authorization))
                else: result = coordinator.inspect()
            print(json.dumps(result, indent=2))
    except (Blocked, OSError, ValueError, KeyError, StopIteration, IndexError, TypeError) as error:
        print(json.dumps({"status": "blocked", "reason": str(error) or f"{type(error).__name__}: {error!r}"}), file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
