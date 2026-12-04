import { test } from "node:test";
import assert from "node:assert/strict";
import { addNote, toggleNote, visibleNotes } from "./notes.js";
test("create, complete and filter notes without changing prior state", () => {
  const empty = [];
  const added = addNote(empty, "  Review delivery  ", "one");
  assert.deepEqual(empty, []);
  assert.equal(added[0].title, "Review delivery");
  assert.equal(visibleNotes(added, "open").length, 1);
  const completed = toggleNote(added, "one");
  assert.equal(added[0].complete, false);
  assert.equal(visibleNotes(completed, "complete").length, 1);
  assert.equal(visibleNotes(completed, "open").length, 0);
  const reopened = toggleNote(completed, "one");
  assert.equal(visibleNotes(reopened, "open").length, 1);
  assert.equal(completed[0].complete, true);
  const before = structuredClone(completed);
  assert.deepEqual(visibleNotes(completed, "all"), completed);
  visibleNotes(completed, "complete");
  assert.deepEqual(completed, before);
  const expanded = addNote(completed, "Another note", "two");
  assert.equal(expanded.length, 2);
  assert.equal(visibleNotes(expanded, "all").length, 2);
  assert.deepEqual(completed, before);
});
test("reject blank notes without changing an existing list", () => {
  const notes = addNote([], "Existing note", "one");
  const before = structuredClone(notes);
  for (const blank of ["", " \n ", "\t"]) {
    assert.throws(() => addNote(notes, blank, "unused"), /Write a note/);
    assert.deepEqual(notes, before);
  }
});
