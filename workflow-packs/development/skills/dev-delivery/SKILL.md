---
name: dev-delivery
description: Judgment for the Dev routes of Sonata. How to write a spec a product manager can approve, show a defect with a test that fails first, review specs and code, plan parts, test what users see, and write honest receipts.
---

# Development delivery

Each step's message says what to do and what to hand in. This is the judgment behind it.

## A spec a product manager can approve
- Start with the user's problem and the change in plain words; put code details after.
- Make each requirement something a person can observe: `- **R1:** On the notes page, Export CSV downloads a file with one row per note.`, not "CSV export works". One behaviour per requirement.
- Requirements describe what the product does for its users, never who checks it, which bot runs or how Sonata works.
- Keep IDs stable when you edit; a requirement added later gets a new ID (`R2a`, `R5`).
- Say what is out of scope, and give a recommended answer to every open product question.
- Template: [assets/spec.md](assets/spec.md).

## A defect, test first
- A test that shows a defect fails for the reason the user reported, and for no other: write the smallest one that checks what goes wrong for the user, in the style of the project's own tests.
- Run only that test, with a command that runs it alone, so that its failure is the defect's and not a test that already failed.
- Commit the test before any fix, so the commits show it failing before the fix and passing after it.
- When you check a reproduction, read the test and its output: one that fails on a typo, a missing setup or another defect shows nothing, and one that would still fail after a fix proves nothing.
- Fix the cause, not only the case the test tries. Change the test only when it is wrong, and say why: a changed test can hide the defect.
- When you review a fix, check that the test that failed now passes because the defect is gone. If the fix changed the test, check that it still shows the defect the user reported.

## Reviewing
- Check the work against the request and the approved spec first, then correctness, missing cases, regressions and tests.
- A part of a larger change is reviewed for what it builds: its own commits since the commit it started from, against the requirements its request names.
- A delivery is reviewed for its own commits since the commit it started from. Earlier deliveries of the project are already on the branch below it and are not part of the change.
- Read the code and run the tests yourself; don't trust a summary.
- Name each problem with its file and line and what would fix it. Ask for changes only for what must change; mention the rest as suggestions.
- Suggest a lesson only when the changes you asked for taught a fact about this project that later work should know, such as a helper to use or two places that must change together: one or two sentences that stand on their own, never a summary of the change.

## Sizing and ordering parts
- A part is one change a reviewer can read in one sitting: one behaviour, a few files, its own tests.
- Build what others rely on first: data before the screens that show it.
- Chain a part to the one before it when it makes no sense without it.

## Testing what a user sees
- Test in a browser only when the Code section says browser testing works here. Then do what the user would do: open the page, click, type, and look at the result. Keep screenshots.
- Never use the user's own browser, screen or apps, for example through a computer-use or desktop-control tool: the user is working on them. Where browser testing works, a browser tool that opens its own browser is fine.
- Unit tests and HTTP requests support a browser check; they don't replace it. Without one, say plainly what you couldn't test the way a user would.

## A good receipt
- Records what you actually ran: commands, exit codes and the files that show the output.
- Covers each requirement with the evidence that shows it working.
- Names what you didn't or couldn't check. An honest failed or blocked check helps; a check you didn't run is never a pass.
- A check that fails only where it already failed before this change, such as a known failing test the request leaves alone, is `failed_before`: name the failing tests in its reason and attach the output. Sonata accepts it only if its setup check saw the same command fail. If the change broke it, it is `failed` and the verdict is `changes_needed`; if you can't tell, hand in `blocked` and say why.
- Sonata's receipt rules are not the user's to settle. When Sonata refuses a receipt, fix it as the message says or hand in `blocked`; ask the user only what the product needs.
- Format: [references/receipts.md](references/receipts.md).
