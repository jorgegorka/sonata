import { createEffect, createSignal, onSettled } from "solid-js";
import type { Terminal } from "@xterm/xterm";
import { consoleColors, onConsoleColors } from "../omarchyTheme";
import { INITIAL_TERMINAL, REFRESH_MS, TERMINAL_COLS, TERMINAL_ROWS, afterFailure, afterRead, showsReadFailed } from "../terminal";
import { useProjectApi } from "./context";
import { t } from "./i18n";

interface Props {
  sessionId: string;
  onRunning?: (running: boolean) => void;
  noteWhenStopped?: boolean;
}

export default function TerminalView(props: Props) {
  const api = useProjectApi();
  let host!: HTMLDivElement;
  const [terminal, setTerminal] = createSignal<Terminal | null>(null);
  const [state, setState] = createSignal(INITIAL_TERMINAL);
  onSettled(() => {
    let alive = true;
    let dispose: (() => void) | undefined;
    void Promise.all([import("@xterm/xterm"), import("@xterm/xterm/css/xterm.css")]).then(([{Terminal}]) => {
      if (!alive) return;
      const instance = new Terminal({cols: TERMINAL_COLS, rows: TERMINAL_ROWS, disableStdin:true,
        convertEol:true, cursorBlink:false, cursorInactiveStyle:"none", fontSize:12, theme:consoleColors()});
      instance.open(host);
      const stop = onConsoleColors(theme => { instance.options.theme = theme; });
      dispose = () => { stop(); instance.dispose(); };
      setTerminal(instance);
    }).catch(() => { if (alive) setState(afterFailure); });
    return () => { alive = false; dispose?.(); };
  });
  createEffect(() => props.sessionId, id => {
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    setState(INITIAL_TERMINAL);
    async function read() {
      try {
        const result = await api.sessionTerminal(id);
        if (!alive) return;
        setState(previous => afterRead(previous, result));
        props.onRunning?.(result !== null);
      } catch {
        if (alive) setState(afterFailure);
      } finally {
        if (alive) timer = setTimeout(read, REFRESH_MS);
      }
    }
    void read();
    return () => { alive = false; clearTimeout(timer); };
  });
  createEffect(() => ({ instance: terminal(), screen: state().screen }), ({instance,screen}) => {
    if (!instance) return;
    let alive = true;
    instance.reset();
    if (screen !== null) instance.write(screen, () => { if (alive) host.scrollTop = host.scrollHeight; });
    return () => { alive = false; };
  });
  return <div class="terminal-view">
    <div ref={host} class="terminal-host" hidden={state().running === false} />
    {props.noteWhenStopped !== false && state().running === false && <p class="muted">{t("terminal.notRunning")}</p>}
    {showsReadFailed(state()) && <p class="muted">{t("terminal.readFailed")}</p>}
  </div>;
}
