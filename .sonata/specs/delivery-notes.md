# Delivery Notes acceptance fixture

## Goal & Context
A local web app for exercising Sonata development receipts and browser QA.

## Architecture & Data Models
Notes have an ID, title and completion flag. State lasts for the current page.
Pure JavaScript functions provide add, toggle and filter behavior.

## API Contracts
Run `npm start` in `fixtures/delivery-notes` for localhost port 4178. The server
serves only `/` and `/notes.js`. Run `npm test` for deterministic domain checks.

## Edge Cases & Constraints
Reject blank notes, trim titles, render text safely, and preserve state when
filters change. No accounts, database, external service or persistence.

## Acceptance Criteria
- **R1:** Creating, completing, reopening and filtering notes preserves prior arrays; blank input is rejected. Evidence: `node --test fixtures/delivery-notes/notes.test.js` with exit code and output.
- **R2:** In a real browser, add two named notes, complete one, switch between Open and Completed, reopen it, and confirm the visible counts and titles. Evidence: browser interactions and screenshots.
- **R3:** A blank submission displays an accessible error without adding a note. Evidence: a browser interaction and screenshot.

## Boundaries
Local testing only. No remote, publication, credentials or production data.
The early receipt trial covers R1; final browser acceptance covers R2 and R3.

## Decision Context
This small web app is the live target because Sonata's own Tauri UI is a poor
fixture for testing the development workflow's browser capabilities.
