import type { Bot, Provider } from "./api";
import { isCommandError } from "./errors";
import { sameIds } from "./skills";

export const PROVIDERS: Provider[] = ["claude", "codex", "grok", "opencode", "antigravity"];

/** The effort levels each tool's CLI takes, lowest first; a tool with none has no effort setting. A model may take
 * fewer: the Effort selects offer what the engine reads from the tool's own list of models (`useEffortLevels`), and
 * these only when it can't answer. The engine checks its own list (`EFFORT_LEVELS` in `provider.rs`), and a test
 * keeps this one the same. */
export const EFFORT_LEVELS: Record<Provider, string[]> = {
  claude: ["low", "medium", "high", "xhigh", "max"],
  codex: ["low", "medium", "high", "xhigh", "max", "ultra"],
  cursor: [],
  grok: ["low", "medium", "high", "xhigh"],
  opencode: [],
  antigravity: ["low", "medium", "high", "xhigh", "max"],
};

/** `effort` if `provider`'s CLI takes it, else "": Default, the CLI's own setting. */
export const effortFor = (provider: Provider, effort: string): string =>
  EFFORT_LEVELS[provider]?.includes(effort) ? effort : "";

/** What an Effort select offers after Default: `levels`, and the bot's `effort` when its model doesn't take it, so the
 * select shows what the bot has. Saving that is refused, with the levels the model takes. */
export const effortOptions = (levels: string[], effort: string): string[] =>
  effort && !levels.includes(effort) ? [...levels, effort] : levels;

export function modelPlaceholderKey(provider: Provider): string {
  return provider === "opencode" ? "createBot.modelPlaceholderOpencode" : "createBot.modelPlaceholder";
}

export interface BotDraft {
  display_name: string;
  color: string;
  provider: Provider;
  model: string;
  /** "": Default, the CLI's own setting. */
  effort: string;
  instructions: string;
  skill_ids: string[];
}

export function draftOf(bot: Bot): BotDraft {
  return {
    display_name: bot.display_name,
    color: bot.color,
    provider: bot.provider,
    model: bot.model ?? "",
    effort: bot.effort ?? "",
    instructions: bot.instructions,
    skill_ids: bot.skill_ids,
  };
}

export function editNotes(bot: Bot, draft: BotDraft): string[] {
  const reachesCli =
    draft.display_name.trim() !== bot.display_name ||
    draft.provider !== bot.provider ||
    (draft.model.trim() || null) !== bot.model ||
    (draft.effort || null) !== (bot.effort ?? null) ||
    draft.instructions !== bot.instructions ||
    !sameIds(draft.skill_ids, bot.skill_ids);
  if (!reachesCli) return [];
  if (draft.provider !== bot.provider) return ["botForm.appliesNext", "botForm.providerSwitch"];
  if (bot.provider === "grok") return ["botForm.appliesNext", "botForm.grokNewConversation"];
  if (bot.provider === "antigravity") return ["botForm.appliesNext", "botForm.antigravityNewConversation"];
  if (bot.provider === "opencode" && (draft.model.trim() || null) !== (bot.model?.trim() || null)) {
    return ["botForm.appliesNext", "botForm.opencodeNewModel"];
  }
  return ["botForm.appliesNext"];
}

export function deletedAnyway(e: unknown): boolean {
  return isCommandError(e) && (e.code === "trashFailed" || e.code === "skillTrashFailed");
}
