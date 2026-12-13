import type { RunGlance, RunStatus, RunView, Attachment, EvidenceStatus, ReceiptStage, PlanReview } from "../api";

export type Position = "now" | "next" | "later";
export interface Feature {
  id: string;
  title: string;
  description: string;
  priority: number;
  position: Position;
  milestone: string | null;
  starts: string | null;
  target: string | null;
  completed_at: string | null;
  archived_at: string | null;
  updated_at: string;
  dependencies: string[];
}
export interface Milestone {
  id: string;
  title: string;
  target: string | null;
}
export interface Delivery {
  id: string;
  title: string;
  state: string;
  outcome: string | null;
  run: string | null;
  feature: string | null;
  manual: boolean;
}
export interface Roadmap {
  features: Feature[];
  milestones: Milestone[];
  deliveries: Delivery[];
}
export type Change =
  | ({ kind: "feature"; id?: string } & Omit<Feature, "id" | "updated_at" | "completed_at" | "archived_at">)
  | { kind: "milestone"; id?: string; title: string; target: string | null }
  | { kind: "remove_milestone"; id: string }
  | { kind: "move"; id: string; position: Position; before?: string }
  | { kind: "archive" | "complete"; id: string; value: boolean }
  | { kind: "link"; delivery: string; feature: string | null };

export interface RunSummary {
  id: string;
  workflow: string | null;
  name: string;
  status: RunStatus;
  started: string;
  ended: string | null;
  delivery: string | null;
  parent: string | null;
  pause: string | null;
  activity: string | null;
}
export interface RunRow extends Omit<RunSummary, "parent" | "activity"> {
  request: string;
  step: string | null;
  bot: string | null;
  round: number | null;
}
export interface RunDetail {
  view: RunView;
  glance: RunGlance;
  approvals: {
    ord: number;
    status: string;
    by: string | null;
    decided: string | null;
    comment: string | null;
    files: Attachment[];
  }[];
  decisions: { visit: string; question: string; answer: string | null; date: string | null; status: string }[];
}
export interface Requirement {
  key: string;
  label: string;
  planned: boolean;
  implemented: boolean;
  verified: boolean;
  parts: { plan: string; key: string; title: string; result: string | null; done: boolean }[];
  qa: string | null;
  implementation: string | null;
}
export interface Specification {
  run: string;
  message: string;
  index: number;
  name: string;
  hash: string | null;
  date: string;
  decided: string | null;
  by: string | null;
  comment: string | null;
  approval: string | null;
  step: string | null;
  status: string;
  current: boolean;
  requirements: Requirement[] | null;
}
export interface Plan {
  id: string;
  title: string;
  run: string | null;
  delivery: string | null;
  status: string;
  date: string;
  done: number;
  total: number;
  controlled: boolean;
  phase: PlanReview["phase"] | null;
}
export interface Review {
  quality?: import("../api").QualityEvidence;
  run: string;
  step?: string;
  title: string;
  bot: string;
  reviewer?: string;
  writer?: string;
  commit?: string;
  overridden?: boolean;
  date: string;
  message: string | null;
  status: string;
  stage: ReceiptStage | null;
  receipt?: string;
  checks: { name: string; status: EvidenceStatus }[];
  proof?: boolean;
  severity: string[];
  plan?: string;
  round?: number;
}
export interface HubData {
  runs: RunSummary[];
  plans: Plan[];
  specs: Specification[];
  reviews: Review[];
}
export interface Filter {
  search?: string;
  feature?: string;
  workflow?: string;
  status?: string;
  bot?: string;
  date?: string;
  delivery?: string;
  severity?: string;
  stage?: string;
  view?: string;
  offset?: number;
  selected?: string;
  run?: string;
}
