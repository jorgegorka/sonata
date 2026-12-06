import type { Message, ReviewDepth } from "./api";

/** A task a bot suggested in a chat with `sbot board propose`. Every word of it is the bot's until the user creates
 * the task. */
export interface Proposal {
  title: string;
  /** The suggested workflow, by name: the user's project may have renamed or removed it since. */
  workflow: string;
  why: string;
  request: string;
  /** Sonata's copies of the files the bot attached. */
  files: string[];
  /** The handle of the bot that suggested it. */
  bot: string;
  /** The review the bot suggests for the task, when it suggested one; the user decides in the task form. */
  review?: ReviewDepth;
}

/** The suggestion a `delivery_proposal` message carries, or null for any other message. */
export function proposalOf(message: Message, bot: string): Proposal | null {
  if (message.system_code !== "delivery_proposal") return null;
  const { title, workflow, why, request, review } = message.system_params ?? {};
  if (![title, workflow, why, request].every((field) => typeof field === "string")) return null;
  const proposal: Proposal = { title, workflow, why, request, files: message.attachments.map((file) => file.path), bot };
  return review === "none" || review === "one" ? { ...proposal, review } : proposal;
}
