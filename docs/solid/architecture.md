# Solid frontend

The candidate uses the standard commands in the repository README. Install the lockfile with
Node 22.12 or newer. Vite compiles the main app in `app/src/solid/main.tsx` and the separate
`pickbox.html` entry. Both use the same Rust commands, app identifier and data paths as de25fbf.

## State ownership

- `createApplication` in `stores.ts` owns settings, providers, project selection, global skills,
  pause status and usage limits. It registers one native `ui-event` listener. Project stores run
  under separate disposable roots so navigating away preserves drafts and incoming events.
- Use `useProjectApi()` inside a project context. It binds commands to the existing
  `projectApi(id)` and registers local listeners with the dispatcher. Global events fan out
  to every live project. Archiving disposes the corresponding root.
- `resources.ts` keeps ordered IDs and indexed rows. Refreshes reuse equivalent rows.
  A read in flight coalesces later requests and discards superseded responses. A change of
  conversation cancels the prior read. The state reducer reconciles messages and tombstones.
- `boardModel.ts` indexes direct children, session owners and reverse dependencies.
  A task reads its own member sessions, bot providers and activity. The composer edits one
  project draft. New cards and task computations are counted separately by the benchmark.
- `DrawerFrame` owns the persistent drawer. Each selected conversation supplies header controls
  and content. Closing a terminal disposes the xterm instance, polling and theme listener.
- `WorkflowEditor.tsx` projects Sonata definitions onto Solid Flow. Coordinates are written back
  to the existing workflow format. Graph views, xterm, additional locales and secondary Hub
  pages load on demand. The workflow model and graph transforms are framework independent.
- `Markdown.tsx` converts Markdown into typed nodes using Unified and Remark. Renderer policies
  vary by surface. Raw HTML is displayed as text. External links use the shared URL policy.

## Validation

See [the benchmark guide](../../scripts/ui-bench/README.md) for controlled workloads, browser
checks and the native restart and rollback procedure. The [inventory](inventory.md) lists the
original surfaces. `tests.json` pins the original test names and their multiplicities. Run
`coverage.py` against a Vitest JSON report to check those names. The activity tests inspect
row identity and serialized trailing refreshes under the new store model. A name match alone
cannot establish that assertions or manual journeys are equivalent.

The [acceptance record](acceptance.md) identifies the measured app tree and open checks.
The dashboard uses shared Answer and Progress components. Importing these from the Runs or
Roadmap route would include both routes in the initial bundle. Keep the Hub styles ahead of
the general stylesheet to preserve the cascade on dashboard headings and page spacing.
