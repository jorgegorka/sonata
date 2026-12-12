import { useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { ask } from "@tauri-apps/plugin-dialog";
import { LESSONS_SENT, USER, type Lesson } from "../api";
import { errorMessage } from "../errors";
import { useProjectApi } from "../projectContext";
import { Button } from "./ui";

type Api = ReturnType<typeof useProjectApi>;
/** A change to the project's lessons; the engine answers with the whole list. */
type Change = (api: Api) => Promise<Lesson[]>;
/** Runs `change` unless another runs; true once the list it answered shows. A refusal goes to `refused`. */
type Run = (change: Change, refused?: (e: unknown) => void) => Promise<boolean>;

interface Props {
  origin?: (lesson: Lesson) => React.ReactNode;
  /** The project's lessons, as last read or answered; null until read. */
  lessons: Lesson[] | null;
  /** Shows the list a change answered with. */
  onAnswer: (lessons: Lesson[]) => void;
  onError: (e: unknown) => void;
}

/** One change at a time, from a list or a card. */
function useChange(onAnswer: (lessons: Lesson[]) => void, onError: (e: unknown) => void): { busy: boolean; run: Run } {
  const api = useProjectApi();
  const [busy, setBusy] = useState(false);
  const run: Run = async (change, refused = onError) => {
    if (busy) return false;
    setBusy(true);
    try {
      onAnswer(await change(api));
      return true;
    } catch (error) {
      refused(error);
      return false;
    } finally {
      setBusy(false);
    }
  };
  return { busy, run };
}

/** Who wrote a lesson, then its text in quotes: a bot's words are always shown as its own, never as the user's or Sonata's. */
function LessonQuote({ lesson }: { lesson: Lesson }) {
  const { t } = useTranslation();
  const handle = lesson.author.trim();
  const by = lesson.author === USER ? t("lessons.byUser")
    : handle ? t("lessons.suggested", { bot: handle }) : t("lessons.suggestedByBot");
  return <figure className="lesson-quote"><figcaption>{by}</figcaption><blockquote>{lesson.text}</blockquote></figure>;
}

/** Runs `then` when Enter is pressed in a one-line field. */
const onEnter = (then: () => void) => (event: KeyboardEvent<HTMLInputElement>) => {
  if (event.key === "Enter" && !event.nativeEvent.isComposing) { event.preventDefault(); then(); }
};

/** The Overview's Lessons list: every lesson of the project with who wrote it, whether it reaches the bots, and what the
 * user can do with it. Only kept lessons are sent, the `LESSONS_SENT` newest; the engine says which (`sent`). */
export default function LessonsPanel({ origin, lessons, onAnswer, onError }: Props) {
  const { t } = useTranslation();
  const { busy, run } = useChange(onAnswer, onError);
  const [text, setText] = useState("");
  const [refused, setRefused] = useState<unknown>(null);
  const add = async () => {
    if (!text.trim()) return;
    setRefused(null);
    if (await run(api => api.addLesson(text), setRefused)) setText("");
  };
  return <section className="overview-lessons">
    <div className="overview-section-heading"><h2>{t("lessons.title")}</h2></div>
    <p className="muted">{t("lessons.intro")}</p>
    {lessons && (lessons.length === 0 ? <p className="muted">{t("lessons.empty")}</p>
      : <ul className="lesson-list">{lessons.map(lesson => <LessonRow origin={origin?.(lesson)} key={lesson.id} lesson={lesson} busy={busy} run={run} />)}</ul>)}
    <div className="lesson-add">
      <input aria-label={t("lessons.new")} value={text} onChange={e => setText(e.target.value)} onKeyDown={onEnter(() => void add())} />
      <Button disabled={busy || !text.trim()} onClick={() => void add()}>{t("lessons.add")}</Button>
    </div>
    {refused != null && <p className="error-text" role="alert">{errorMessage(t, refused)}</p>}
  </section>;
}

/** A lesson in the list. A suggested one is kept or discarded; a kept one retired; a retired or discarded one kept again.
 * Any but a discarded one can be edited, and then reads as the user's. */
function LessonRow({ lesson, busy, run, origin }: { origin?: React.ReactNode; lesson: Lesson; busy: boolean; run: Run }) {
  const { t } = useTranslation();
  const [editing, setEditing] = useState<string | null>(null);
  const [refused, setRefused] = useState<unknown>(null);
  const { id, state } = lesson;
  const save = async () => {
    if (editing === null) return;
    setRefused(null);
    if (await run(api => api.editLesson(id, editing), setRefused)) setEditing(null);
  };
  const remove = async () => {
    const sure = await ask(t("lessons.deleteConfirm"), {
      title: t("lessons.delete"), okLabel: t("lessons.delete"), cancelLabel: t("lessons.cancel"), kind: "warning",
    });
    if (sure) await run(api => api.deleteLesson(id));
  };
  const status = state === "retired" ? t("lessons.retired") : state === "discarded" ? t("lessons.discarded")
    : state === "kept" && !lesson.sent ? t("lessons.notSent", { count: LESSONS_SENT }) : null;
  return <li className={`lesson ${state}`}>
    {origin}
    {editing === null ? <LessonQuote lesson={lesson} /> : <div className="lesson-edit">
      <input aria-label={t("lessons.text")} value={editing} autoFocus onChange={e => setEditing(e.target.value)}
        onKeyDown={onEnter(() => void save())} />
      {refused != null && <p className="error-text" role="alert">{errorMessage(t, refused)}</p>}
    </div>}
    {status && <p className="lesson-status muted">{status}</p>}
    <div className="actions start">
      {editing !== null ? <>
        <Button disabled={busy} onClick={() => void save()}>{t("lessons.save")}</Button>
        <Button variant="ghost" onClick={() => { setEditing(null); setRefused(null); }}>{t("lessons.cancel")}</Button>
      </> : <>
        {state !== "kept" && <Button disabled={busy} onClick={() => void run(api => api.keepLesson(id))}>{t("lessons.keep")}</Button>}
        {state === "proposed" && <Button disabled={busy} onClick={() => void run(api => api.discardLesson(id))}>{t("lessons.discard")}</Button>}
        {state !== "discarded" && <Button variant="ghost" disabled={busy} onClick={() => setEditing(lesson.text)}>{t("lessons.edit")}</Button>}
        {state === "kept" && <Button variant="ghost" disabled={busy} onClick={() => void run(api => api.retireLesson(id))}>{t("lessons.retire")}</Button>}
        <Button variant="ghost" disabled={busy} onClick={() => void remove()}>{t("lessons.delete")}</Button>
      </>}
    </div>
  </li>;
}

/** A delivery's suggested lessons on its card, each quoted under its bot, to keep or discard there; the Lessons list has
 * the rest. `suggested` is what the Overview last read; `listed`, the Lessons list as last read or answered, so a lesson
 * the user decided on leaves the card at once. */
export function SuggestedLessons({ suggested, listed, onAnswer, onError }: {
  suggested: Lesson[]; listed: Lesson[] | null; onAnswer: (lessons: Lesson[]) => void; onError: (e: unknown) => void;
}) {
  const { t } = useTranslation();
  const { busy, run } = useChange(onAnswer, onError);
  const shown = listed ? suggested.flatMap(lesson => listed.filter(now => now.id === lesson.id && now.state === "proposed"))
    : suggested;
  if (shown.length === 0) return null;
  return <div className="delivery-lessons">
    <p className="delivery-lessons-title">{t("lessons.title")}</p>
    {shown.map(lesson => <div key={lesson.id} className="delivery-lesson">
      <LessonQuote lesson={lesson} />
      <div className="actions start">
        <Button disabled={busy} onClick={() => void run(api => api.keepLesson(lesson.id))}>{t("lessons.keep")}</Button>
        <Button variant="ghost" disabled={busy} onClick={() => void run(api => api.discardLesson(lesson.id))}>{t("lessons.discard")}</Button>
      </div>
    </div>)}
  </div>;
}
