import { createSignal, onSettled } from "solid-js";
import { t } from "./i18n";
import { api } from "../api";
import { type SessionView } from "../api";
import { renamedTo } from "../state";

interface Props {
  session: SessionView;
  label: string;
  onError: (error: unknown) => void;
}

export default function SessionName(props: Props) {
  const [editing, setEditing] = createSignal(false);

  return (
    <>
      {!editing() ? (
        <button class="session-name" title={t("chat.rename")} onClick={() => setEditing(true)}>
          {props.label}
        </button>
      ) : (
        <SessionNameInput
          session={props.session}
          label={props.label}
          onDone={() => setEditing(false)}
          onError={props.onError}
        />
      )}
    </>
  );
}

export function SessionNameInput(props: Props & { onDone: () => void }) {
  const shown = props.session.title?.trim() ? props.session.title : props.label;
  const [draft, setDraft] = createSignal(shown);

  let input!: HTMLInputElement;
  onSettled(() => {
    input.focus();
  });
  let cancelled = false;

  function finish() {
    const name = cancelled ? null : renamedTo(draft(), shown);
    props.onDone();
    if (name !== null) api.renameSession(props.session.id, name).catch(props.onError);
  }

  function onKey(e: KeyboardEvent & { currentTarget: HTMLInputElement }) {
    if (e.key === "Enter" && !e.isComposing) {
      e.currentTarget.blur();
    } else if (e.key === "Escape") {
      cancelled = true;
      e.currentTarget.blur();
    }
  }

  return (
    <input
      ref={input}
      class="session-name-input"
      type="text"
      autofocus
      maxlength={60}
      aria-label={t("chat.rename")}
      placeholder={props.label}
      value={draft()}
      spellcheck="false"
      onInput={(e) => setDraft(e.currentTarget.value)}
      onFocus={(e) => e.currentTarget.select()}
      onBlur={finish}
      onKeyDown={onKey}
    />
  );
}
