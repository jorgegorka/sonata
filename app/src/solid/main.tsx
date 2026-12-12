import { render } from "@solidjs/web";
import { installOmarchyTheme } from "../omarchyTheme";
import "../styles.css";

installOmarchyTheme();
render(() => <main class="main" aria-busy="true">Sonata</main>, document.getElementById("root")!);
