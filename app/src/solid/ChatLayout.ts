import type { JSX } from "@solidjs/web";

export interface ChatLayout {
  metadata: JSX.Element;
  actions: JSX.Element;
  content: JSX.Element;
}

export type RenderChatLayout = (layout: ChatLayout) => JSX.Element;
