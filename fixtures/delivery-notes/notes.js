export function addNote(notes, text, id = crypto.randomUUID()) {
  const title = text.trim();
  if (!title) throw new Error("Write a note first.");
  return [...notes, { id, title, complete: false }];
}
export function toggleNote(notes, id) {
  return notes.map(note => note.id === id ? { ...note, complete: !note.complete } : note);
}
export function visibleNotes(notes, filter) {
  return notes.filter(note => filter === "all" || (filter === "complete" ? note.complete : !note.complete));
}
