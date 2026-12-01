import type { ReactNode } from "react";

export interface ChatLayout {
  metadata: ReactNode;
  actions: ReactNode;
  content: ReactNode;
}

export type RenderChatLayout = (layout: ChatLayout) => ReactNode;
