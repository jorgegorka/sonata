#!/usr/bin/env python3
"""Authorized same-repository draft PR/MR publication. Never merges or releases.

This release is tested with mocked forges only. Requires a completed, accepted
final verification at the exact current candidate. See the pack README.
"""
import argparse
import fcntl
import json
from pathlib import Path
import re
import sys
from urllib.parse import urlparse
from coordinator import Coordinator, Blocked, command, digest, git, require


def remote_identity(url):
    if re.match(r"^[^/@:]+@[^/:]+:", url):
        host, path = url.split("@", 1)[1].split(":", 1)
    else:
        parsed = urlparse(url)
        require(parsed.scheme in {"https", "ssh"} and parsed.hostname and not parsed.password, "Unsupported forge remote URL.")
        host, path = parsed.hostname, parsed.path.lstrip("/")
    return host.lower(), path.removesuffix(".git").rstrip("/")


def find_existing(forge, repo, branch, base, run=command):
    if forge == "github":
        items = json.loads(run(["gh", "pr", "list", "--repo", repo, "--state", "all", "--head", branch, "--base", base,
                               "--limit", "100", "--json", "url,state,headRefName,baseRefName,isCrossRepository"]))
        require(len(items) < 100, "Ambiguous large publication history; inspect manually.")
        items = [x for x in items if x["headRefName"] == branch and x["baseRefName"] == base and not x["isCrossRepository"]]
        return [{"url": x["url"], "open": x["state"] == "OPEN"} for x in items]
    items = json.loads(run(["glab", "mr", "list", "--repo", "https://" + repo, "--all", "--source-branch", branch, "--target-branch", base,
                           "--per-page", "100", "--output", "json"]))
    require(len(items) < 100, "Ambiguous large publication history; inspect manually.")
    items = [x for x in items if x["source_branch"] == branch and x["target_branch"] == base and x["source_project_id"] == x["target_project_id"]]
    return [{"url": x["web_url"], "open": x["state"] == "opened"} for x in items]


def publish(coordinator, title, body_path, run=command, reconciled_absent=None):
    s, config = coordinator.state, coordinator.state["config"]
    auth = s.get("publication_authorization", config.get("publication"))
    require(auth and auth.get("authorized") is True and auth.get("approval_reference"), "Local-only batch: publication requires explicit recorded authorization.")
    require(auth["forge"] in {"github", "gitlab"}, "Choose GitHub or GitLab.")
    require(auth["branch"] == config["branch"], "Publication branch differs from the authorized batch branch.")
    require(auth["base"] != auth["branch"], "Source and target branches must differ.")
    require(title.strip() and Path(body_path).is_file(), "Prepare a concrete title and body file first.")
    ready = coordinator.ready()
    candidate = ready["candidate"]
    tree = s["worktree"]
    urls = git(tree, "remote", "get-url", "--push", "--all", auth["remote"]).decode().splitlines()
    require(urls == [auth["remote_url"]], "Push remote changed or has multiple destinations.")
    host, path = remote_identity(urls[0])
    require(auth["repository"] == f"{host}/{path}", "Forge repository differs from the authorized push remote.")
    pin = {"candidate": candidate, "authorization": auth, "title": title, "body_sha256": digest(Path(body_path).read_bytes())}
    previous = s.get("publication_state")
    require(not previous or previous["pin"] == pin, "Publication inputs changed; inspect the existing attempt before proceeding.")
    existing = find_existing(auth["forge"], auth["repository"], auth["branch"], auth["base"], run)
    require(len(existing) <= 1, "Multiple matching PRs/MRs; resolve explicitly.")
    if existing:
        require(existing[0]["open"], "A matching request is already closed/merged; do not create another.")
        # An existing matching request is returned without pushing or rewriting it.
        s["publication_state"] = {"pin": pin, "phase": "created" if previous and previous["phase"] == "created" else "found", "url": existing[0]["url"]}
        coordinator.save()
        return {"url": existing[0]["url"], "existing": True, "candidate_published": False}
    if reconciled_absent is not None:
        require(reconciled_absent.strip() and previous and previous["phase"] == "creating", "Reconciliation requires an uncertain attempt and the actual explicit absence-confirmation reference.")
        s.setdefault("publication_reconciliations", []).append({"reference": reconciled_absent, "pin": pin, "matching_requests": 0})
        previous["phase"] = "reconciled_absent"
        coordinator.save()
    require(not previous or previous["phase"] != "creating", "Creation outcome is uncertain. Reconcile with the forge/user; never blindly create again.")
    s["publication_state"] = {"pin": pin, "phase": "pushing"}
    coordinator.save()
    git(tree, "check-ref-format", "--branch", auth["branch"])
    git(tree, "push", "--porcelain", "--", auth["remote"], f"{candidate['head_sha']}:refs/heads/{auth['branch']}")
    remote = git(tree, "ls-remote", "--heads", urls[0], f"refs/heads/{auth['branch']}").decode().split()
    require(remote == [candidate["head_sha"], f"refs/heads/{auth['branch']}"], "Remote branch does not match the reviewed candidate.")
    coordinator.identity()
    s["publication_state"]["phase"] = "creating"
    coordinator.save()
    if auth["forge"] == "github":
        args = ["gh", "pr", "create", "--repo", auth["repository"], "--head", auth["branch"], "--base", auth["base"],
                "--draft", "--title=" + title, "--body-file", str(Path(body_path).resolve())]
    else:
        args = ["glab", "mr", "create", "--repo", "https://" + auth["repository"], "--source-branch", auth["branch"], "--target-branch", auth["base"],
                "--draft", "--title=" + title, "--description-file", str(Path(body_path).resolve()), "--yes", "--push=false"]
    run(args, cwd=tree)
    existing = find_existing(auth["forge"], auth["repository"], auth["branch"], auth["base"], run)
    require(len(existing) == 1 and existing[0]["open"], "Creation response could not be reconciled; retain uncertain state.")
    s["publication_state"].update(phase="created", url=existing[0]["url"])
    coordinator.save()
    return {"url": existing[0]["url"], "existing": False, "candidate_published": True}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--state", type=Path, required=True)
    parser.add_argument("--title", required=True)
    parser.add_argument("--body-file", type=Path, required=True)
    parser.add_argument("--reconciled-absent", metavar="REFERENCE", help="Explicit decision confirming an uncertain attempt created no request; re-queries before retry")
    args = parser.parse_args()
    try:
        with args.state.with_suffix(".lock").open("w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            print(json.dumps(publish(Coordinator(args.state), args.title, args.body_file, reconciled_absent=args.reconciled_absent), indent=2))
    except (Blocked, OSError, ValueError, KeyError, StopIteration, IndexError, TypeError) as error:
        print(json.dumps({"status": "blocked", "reason": str(error)}), file=sys.stderr)
        sys.exit(2)
