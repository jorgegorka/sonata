import { render } from "@solidjs/web";
import { onSettled } from "solid-js";
import { installOmarchyTheme } from "../omarchyTheme";
import "../styles.css";
import App from "./App";

const dispose = render(() => {
  onSettled(() => installOmarchyTheme());
  return <App />;
}, document.getElementById("root")!);
if (import.meta.hot) import.meta.hot.dispose(dispose);
