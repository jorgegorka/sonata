//! Lessons the user keeps for the bots of a project's later deliveries (compounding.md §2.1).
use super::*;
use crate::envelope::flat;
use crate::workflow::prompts::{lessons_section, Author, CodeBrief};

impl Engine {
    /// This project's lessons, in the order the Lessons list shows them (`Store::lessons`), each saying whether it
    /// reaches bots now.
    pub fn lessons(&self) -> Result<Vec<Lesson>> {
        self.store.lessons()
    }

    /// Adds a lesson the user wrote. It is kept at once, so it reaches bots as the newest.
    pub fn add_lesson(&self, text: &str) -> Result<Vec<Lesson>> {
        self.store.add_lesson(&lesson_text(text)?)?;
        self.lessons_changed()
    }

    /// Keeps lesson `id`, which reaches the bots of later deliveries while it is among the newest kept. A lesson the
    /// user kept again after retiring or discarding it counts as kept now.
    pub fn keep_lesson(&self, id: &str) -> Result<Vec<Lesson>> {
        self.decide(id, LessonState::Kept)
    }

    /// Discards lesson `id`: the user doesn't want it. It stays listed until deleted.
    pub fn discard_lesson(&self, id: &str) -> Result<Vec<Lesson>> {
        self.decide(id, LessonState::Discarded)
    }

    /// Retires lesson `id`: it no longer reaches bots, and the next kept one takes its place.
    pub fn retire_lesson(&self, id: &str) -> Result<Vec<Lesson>> {
        self.decide(id, LessonState::Retired)
    }

    /// Gives lesson `id` the user's `text`. From then on it reads as the user's (`From the user:`), not its bot's;
    /// it keeps its state and where it came from.
    pub fn edit_lesson(&self, id: &str, text: &str) -> Result<Vec<Lesson>> {
        let text = lesson_text(text)?;
        if !self.store.edit_lesson(id, &text)? {
            return Err(Refusal::LessonNotFound(id.into()).into());
        }
        self.lessons_changed()
    }

    pub fn delete_lesson(&self, id: &str) -> Result<Vec<Lesson>> {
        if !self.store.delete_lesson(id)? {
            return Err(Refusal::LessonNotFound(id.into()).into());
        }
        self.lessons_changed()
    }

    fn decide(&self, id: &str, state: LessonState) -> Result<Vec<Lesson>> {
        if !self.store.decide_lesson(id, state)? {
            return Err(Refusal::LessonNotFound(id.into()).into());
        }
        self.lessons_changed()
    }

    fn lessons_changed(&self) -> Result<Vec<Lesson>> {
        self.emit(UiEvent::LessonsChanged { project_id: self.store.project_key().to_string() });
        self.lessons()
    }

    /// The lessons section (`prompts::lessons_section`) for a bot of project `project` that works on the code of the
    /// delivery `brief` describes, as the delivery has it, before `CodeBrief::for_role`. The setup check's own brief
    /// asks for no commit: it, and any work started from it, gets none, as it only tries the commands and the browser.
    pub(super) fn lessons_for(&self, project: &str, brief: &CodeBrief) -> Result<Option<String>> {
        if !brief.commits {
            return Ok(None);
        }
        let sent = self.store.scoped(project).sent_lessons()?;
        let lessons: Vec<(Author, &str)> = sent
            .iter()
            .map(|lesson| {
                let author = if lesson.author == USER { Author::User } else { Author::Bot(&lesson.author) };
                (author, lesson.text.as_str())
            })
            .collect();
        Ok(lessons_section(&lessons))
    }
}

/// The user's lesson on one line, trimmed: refused when empty or over `LESSON_MAX` characters.
fn lesson_text(text: &str) -> Result<String> {
    let text = flat(text).trim().to_string();
    if text.is_empty() {
        return Err(Refusal::LessonEmpty.into());
    }
    if text.chars().count() > LESSON_MAX {
        return Err(Refusal::LessonTooLong { max: LESSON_MAX }.into());
    }
    Ok(text)
}
