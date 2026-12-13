import type { JSX } from "@solidjs/web";
import { createSignal } from "solid-js";
import { t } from "./i18n";
import { ask } from "@tauri-apps/plugin-dialog";
import { LESSONS_SENT, USER, type Lesson } from "../api";
import { errorMessage } from "../errors";
import { useProjectApi } from "./context";
import { Button } from "./ui";

type Api = ReturnType<typeof useProjectApi>;
/** A change to the project's lessons; the engine answers with the whole list. */
type Change = (api: Api) => Promise<Lesson[]>;
/** Runs `change` unless another runs; true once the list it answered shows. A refusal goes to `refused`. */
type Run = (change: Change, refused?: (e: unknown) => void) => Promise<boolean>;

interface Props {
  origin?: (lesson: Lesson) => JSX.Element;
  /** The project's lessons, as last read or answered; null until read. */
  lessons: Lesson[] | null;
  /** Shows the list a change answered with. */
  onAnswer: (lessons: Lesson[]) => void;
  onError: (e: unknown) => void;
}

/** One change at a time, from a list or a card. */
function useChange(onAnswer: (lessons: Lesson[]) => void, onError: (e: unknown) => void) {
  const api = useProjectApi();
  const [busy, setBusy] = createSignal(false);
  const run: Run = async (change, refused = onError) => {
    if (busy()) return false;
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
function LessonQuote(props: { lesson: Lesson }) {
  const handle = props.lesson.author.trim();
  const by =
    props.lesson.author === USER
      ? t("lessons.byUser")
      : handle
        ? t("lessons.suggested", { bot: handle })
        : t("lessons.suggestedByBot");
  return (
    <figure class="lesson-quote">
      <figcaption>{by}</figcaption>
      <blockquote>{props.lesson.text}</blockquote>
    </figure>
  );
}

/** Runs `then` when Enter is pressed in a one-line field. */
const onEnter = (then: () => void) => (event: KeyboardEvent) => {
  if (event.key === "Enter" && !event.isComposing) {
    event.preventDefault();
    then();
  }
};

/** The Overview's Lessons list: every lesson of the project with who wrote it, whether it reaches the bots, and what the
 * user can do with it. Only kept lessons are sent, the `LESSONS_SENT` newest; the engine says which (`sent`). */
export default function LessonsPanel(props: Props) {
  const { busy, run } = useChange(props.onAnswer, props.onError);
  const [text, setText] = createSignal("");
  const [refused, setRefused] = createSignal<unknown>(null);
  const add = async () => {
    if (!text().trim()) return;
    setRefused(null);
    if (await run((api) => api.addLesson(text()), setRefused)) setText("");
  };
  return (
    <section class="overview-lessons">
      <div class="overview-section-heading">
        <h2>{t("lessons.title")}</h2>
      </div>
      <p class="muted">{t("lessons.intro")}</p>
      {props.lessons &&
        (props.lessons.length === 0 ? (
          <p class="muted">{t("lessons.empty")}</p>
        ) : (
          <ul class="lesson-list">
            {props.lessons.map((lesson) => (
              <LessonRow origin={props.origin?.(lesson)} lesson={lesson} busy={busy()} run={run} />
            ))}
          </ul>
        ))}
      <div class="lesson-add">
        <input
          aria-label={t("lessons.new")}
          value={text()}
          onInput={(e) => setText(e.currentTarget.value)}
          onKeyDown={onEnter(() => void add())}
        />
        <Button disabled={busy() || !text().trim()} onClick={() => void add()}>
          {t("lessons.add")}
        </Button>
      </div>
      {refused() != null && (
        <p class="error-text" role="alert">
          {errorMessage(t, refused())}
        </p>
      )}
    </section>
  );
}

/** A lesson in the list. A suggested one is kept or discarded; a kept one retired; a retired or discarded one kept again.
 * Any but a discarded one can be edited, and then reads as the user's. */
function LessonRow(props: { origin?: JSX.Element; lesson: Lesson; busy: boolean; run: Run }) {
  const [editing, setEditing] = createSignal<string | null>(null);
  const [refused, setRefused] = createSignal<unknown>(null);
  const { id, state } = props.lesson;
  const save = async () => {
    if (editing() === null) return;
    setRefused(null);
    if (await props.run((api) => api.editLesson(id, editing()!), setRefused)) setEditing(null);
  };
  const remove = async () => {
    const sure = await ask(t("lessons.deleteConfirm"), {
      title: t("lessons.delete"),
      okLabel: t("lessons.delete"),
      cancelLabel: t("lessons.cancel"),
      kind: "warning",
    });
    if (sure) await props.run((api) => api.deleteLesson(id));
  };
  const status =
    state === "retired"
      ? t("lessons.retired")
      : state === "discarded"
        ? t("lessons.discarded")
        : state === "kept" && !props.lesson.sent
          ? t("lessons.notSent", { count: LESSONS_SENT })
          : null;
  return (
    <li class={`lesson ${state}`}>
      {props.origin}
      {editing() === null ? (
        <LessonQuote lesson={props.lesson} />
      ) : (
        <div class="lesson-edit">
          <input
            aria-label={t("lessons.text")}
            value={editing() ?? ""}
            autofocus
            onInput={(e) => setEditing(e.currentTarget.value)}
            onKeyDown={onEnter(() => void save())}
          />
          {refused() != null && (
            <p class="error-text" role="alert">
              {errorMessage(t, refused())}
            </p>
          )}
        </div>
      )}
      {status && <p class="lesson-status muted">{status}</p>}
      <div class="actions start">
        {editing() !== null ? (
          <>
            <Button disabled={props.busy} onClick={() => void save()}>
              {t("lessons.save")}
            </Button>
            <Button
              variant="ghost"
              onClick={() => {
                setEditing(null);
                setRefused(null);
              }}
            >
              {t("lessons.cancel")}
            </Button>
          </>
        ) : (
          <>
            {state !== "kept" && (
              <Button disabled={props.busy} onClick={() => void props.run((api) => api.keepLesson(id))}>
                {t("lessons.keep")}
              </Button>
            )}
            {state === "proposed" && (
              <Button disabled={props.busy} onClick={() => void props.run((api) => api.discardLesson(id))}>
                {t("lessons.discard")}
              </Button>
            )}
            {state !== "discarded" && (
              <Button variant="ghost" disabled={props.busy} onClick={() => setEditing(props.lesson.text)}>
                {t("lessons.edit")}
              </Button>
            )}
            {state === "kept" && (
              <Button
                variant="ghost"
                disabled={props.busy}
                onClick={() => void props.run((api) => api.retireLesson(id))}
              >
                {t("lessons.retire")}
              </Button>
            )}
            <Button variant="ghost" disabled={props.busy} onClick={() => void remove()}>
              {t("lessons.delete")}
            </Button>
          </>
        )}
      </div>
    </li>
  );
}

/** A delivery's suggested lessons on its card, each quoted under its bot, to keep or discard there; the Lessons list has
 * the rest. `suggested` is what the Overview last read; `listed`, the Lessons list as last read or answered, so a lesson
 * the user decided on leaves the card at once. */
export function SuggestedLessons(props: {
  suggested: Lesson[];
  listed: Lesson[] | null;
  onAnswer: (lessons: Lesson[]) => void;
  onError: (e: unknown) => void;
}) {
  const { busy, run } = useChange(props.onAnswer, props.onError);
  const shown = props.listed
    ? props.suggested.flatMap((lesson) =>
        props.listed!.filter((now) => now.id === lesson.id && now.state === "proposed"),
      )
    : props.suggested;

  if (shown.length === 0) return null;
  return (
    <div class="delivery-lessons">
      <p class="delivery-lessons-title">{t("lessons.title")}</p>
      {shown.map((lesson) => (
        <div class="delivery-lesson">
          <LessonQuote lesson={lesson} />
          <div class="actions start">
            <Button disabled={busy()} onClick={() => void run((api) => api.keepLesson(lesson.id))}>
              {t("lessons.keep")}
            </Button>
            <Button variant="ghost" disabled={busy()} onClick={() => void run((api) => api.discardLesson(lesson.id))}>
              {t("lessons.discard")}
            </Button>
          </div>
        </div>
      ))}
    </div>
  );
}
