import { render } from "@solidjs/web";
import { onSettled } from "solid-js";
import { installOmarchyTheme } from "../omarchyTheme";
import App from "./App";
import "../styles.css";

const dispose = render(() => {
  onSettled(() => installOmarchyTheme());
  return <App />;
}, document.getElementById("root")!);
if (import.meta.hot) import.meta.hot.dispose(dispose);
