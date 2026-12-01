import { useContext, type AnchorHTMLAttributes } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { linkAction } from "../links";
import { OpenLinkContext } from "../openLink";

export function MessageLink({ href, children }: AnchorHTMLAttributes<HTMLAnchorElement>) {
  const openInline = useContext(OpenLinkContext);
  return (
    <a
      href={href}
      onClick={(e) => {
        e.preventDefault();
        const action = linkAction(href, e);
        if (action === "ignore" || !href) return;
        if (action === "inline" && openInline) openInline(href);
        else void openUrl(href);
      }}
    >
      {children}
    </a>
  );
}

