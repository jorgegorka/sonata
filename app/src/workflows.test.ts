import i18next, { type TFunction } from "i18next";
import { beforeAll, describe, expect, it } from "vitest";
import de from "../locales/de.json";
import en from "../locales/en.json";
import es from "../locales/es.json";
import fr from "../locales/fr.json";
import vendors from "../../crates/sonata-core/tests/fixtures/vendors.json";
import type {
  BotView,
  DeliveryRoles,
  DeliverySettings,
  IndependenceNow,
  IndependenceView,
  NewWorkflow,
  Provider,
  RunGlance,
  Visit,
  WorkflowDef,
  WorkflowStep,
} from "./api";
import {
  addStep,
  applyReview,
  companyProblems,
  companyRuleWarnings,
  connect,
  glanceLine,
  LIMITS,
  mapBounds,
  mapViewport,
  movedTo,
  needsLayout,
  newStepId,
  pauseText,
  checksAgain,
  placeMissing,
  removeArrow,
  removeStep,
  rosterOf,
  runMapState,
  setOutcome,
  setWho,
  stepCentre,
  tidy,
  toFlow,
  vendorName,
  vendorOf,
  workflowAdvice,
  workflowProblems,
  type Roster,
  type WorkflowProblem,
} from "./workflows";

let t: TFunction;
let tEs: TFunction;
beforeAll(async () => {
  const make = (lng: string) =>
    i18next.createInstance().init({
      lng,
      fallbackLng: "en",
      resources: {
        en: { translation: en },
        es: { translation: es },
        fr: { translation: fr },
        de: { translation: de },
      },
      interpolation: { escapeValue: false },
    });
  t = await make("en");
  tEs = await make("es");
});

const step = (
  id: string,
  name: string,
  bot: string,
  arrows: WorkflowStep["arrows"] = [],
): WorkflowStep => ({
  id,
  name,
  bot_id: bot,
  instructions: "Do it.",
  arrows,
  pos: null,
});
const arrow = (to: string, outcome: string | null = null) => ({ to, outcome });

const ticket = (): NewWorkflow => ({
  name: "Ticket to merge request",
  when_to_use: "A ticket to build.",
  def: {
    version: 1,
    start: "plan",
    steps: [
      step("plan", "Plan", "b-plan", [arrow("implement")]),
      step("implement", "Implement", "b-feature", [arrow("review")]),
      step("review", "Review", "b-review", [
        arrow("test", "approved"),
        arrow("implement", "changes requested"),
      ]),
      step("test", "Test", "b-testing", [
        arrow("done", "passed"),
        arrow("implement", "failed"),
      ]),
    ],
    start_pos: null,
    done_pos: null,
  },
});
/** Plan and Implement run on Anthropic, Review on OpenAI, Test on xAI;
 * @cursor's company is unknown. */
const BOTS: Roster = new Map(
  (
    [
      ["b-plan", "anthropic"],
      ["b-feature", "anthropic"],
      ["b-review", "openai"],
      ["b-testing", "xai"],
      ["b-cursor", null],
    ] as const
  ).map(([id, vendor]) => [id, { handle: id.slice(2), vendor }]),
);

/** The ticket with gates: Review checks Implement for up to 3 rounds on
 * another AI company, and the user approves before Test. */
const gated = (w: NewWorkflow) => {
  const review = w.def.steps[2];
  review.arrows = [
    arrow("approve", "passed"),
    arrow("implement", "changes_needed"),
  ];
  review.verdict = { evidence: "none" };
  review.review = { maker: "implement", max_rounds: 3 };
  review.independent_of = ["implement"];
  w.def.steps.push({
    ...step("approve", "Approve", "", [
      arrow("test", "approved"),
      arrow("implement", "changes_requested"),
    ]),
    kind: "approval",
    instructions: "",
  });
};
const gatedTicket = () => {
  const w = ticket();
  gated(w);
  return w;
};
const review = (w: NewWorkflow) => w.def.steps[2];
const approve = (w: NewWorkflow) => w.def.steps[4];
const first = (w: NewWorkflow) => {
  const [p] = workflowProblems(w, BOTS, []);
  return p && { code: p.code, params: p.params };
};

describe("workflowProblems", () => {
  it("passes the ticket workflow", () => {
    expect(workflowProblems(ticket(), BOTS, [])).toEqual([]);
  });

  it("problems mirror the Rust rules", () => {
    type Change = (w: NewWorkflow) => void;
    const cases: [Change, string, string | undefined][] = [
      [(w) => (w.name = ""), "workflowNameRequired", undefined],
      [(w) => (w.name = "x".repeat(41)), "workflowNameTooLong", undefined],
      [
        (w) => (w.when_to_use = "x".repeat(301)),
        "workflowWhenTooLong",
        undefined,
      ],
      [(w) => (w.def.steps = []), "workflowNoSteps", undefined],
      [
        (w) => {
          for (let i = 0; i < 27; i++)
            w.def.steps.push(step(`x${i}`, `X${i}`, "b-plan"));
        },
        "workflowTooManySteps",
        undefined,
      ],
      [(w) => (w.def.steps[0].name = ""), "workflowStepNameRequired", "plan"],
      [
        (w) => (w.def.steps[0].name = "x".repeat(41)),
        "workflowStepNameTooLong",
        "plan",
      ],
      [
        (w) => (w.def.steps[0].name = "DONE"),
        "workflowStepNameReserved",
        "plan",
      ],
      [
        (w) => (w.def.steps[1].name = "PLAN"),
        "workflowStepNameTaken",
        "implement",
      ],
      [
        (w) => (w.def.steps[2].bot_id = "missing"),
        "workflowStepNoBot",
        "review",
      ],
      [
        (w) => (w.def.steps[2].instructions = "  "),
        "workflowStepInstructionsRequired",
        "review",
      ],
      [(w) => (w.def.start = null), "workflowNoStart", undefined],
      [(w) => (w.def.start = "nope"), "workflowNoStart", undefined],
      [
        (w) => (w.def.steps[2].arrows[0].to = "nope"),
        "workflowArrowTarget",
        "review",
      ],
      [
        (w) => (w.def.steps[2].arrows[1].outcome = null),
        "workflowOutcomeRequired",
        "review",
      ],
      [
        (w) => (w.def.steps[2].arrows[0].outcome = "x".repeat(61)),
        "workflowOutcomeTooLong",
        "review",
      ],
      [
        (w) => (w.def.steps[2].arrows[0].outcome = "a\nb"),
        "workflowOutcomeLine",
        "review",
      ],
      [
        (w) => {
          w.def.steps[2].arrows[0].outcome = "Approved";
          w.def.steps[2].arrows[1].outcome = "approved";
        },
        "workflowOutcomeTaken",
        "review",
      ],
      [
        (w) =>
          (w.def.steps[2].arrows = Array.from({ length: 7 }, (_, i) =>
            arrow("implement", `o${i}`),
          )),
        "workflowTooManyArrows",
        "review",
      ],
      [
        (w) => w.def.steps.push(step("lonely", "Lonely", "b-plan")),
        "workflowUnreachable",
        "lonely",
      ],
      [(w) => (w.def.version = 0), "workflowBadDefinition", undefined],
      [(w) => (w.def.version = 3), "workflowBadDefinition", undefined],
      [(w) => (w.def.steps[1].id = "done"), "workflowBadDefinition", undefined],
      [(w) => (w.def.steps[1].id = ""), "workflowBadDefinition", undefined],
    ];
    cases.forEach(([change, code, stepId], i) => {
      const w = ticket();
      change(w);
      const found = workflowProblems(w, BOTS, []).filter(
        (p) => p.code === code,
      );
      expect(found.length, `case ${i} ${code}`).toBeGreaterThan(0);
      if (stepId) expect(found[0].stepId, `case ${i}`).toBe(stepId);
    });
  });

  it("returns every problem, with the params the texts need", () => {
    const w = ticket();
    w.name = "";
    w.def.steps[0].instructions = "";
    w.def.steps[2].arrows[1].outcome = null;
    const problems = workflowProblems(w, BOTS, []);
    expect(problems.map((p) => p.code)).toEqual([
      "workflowNameRequired",
      "workflowStepInstructionsRequired",
      "workflowOutcomeRequired",
    ]);
    expect(problems[1].params).toEqual({ step: "Plan" });
    expect(problems[2]).toMatchObject({ stepId: "review", arrowIndex: 1 });
    const long = ticket();
    long.name = "x".repeat(41);
    expect(workflowProblems(long, BOTS, [])[0].params).toEqual({ max: "40" });
  });

  it("refuses a name another workflow has, ignoring case", () => {
    const problems = workflowProblems(ticket(), BOTS, [
      "ticket TO merge request",
    ]);
    expect(problems).toEqual([
      {
        code: "workflowNameTaken",
        params: { name: "Ticket to merge request" },
      },
    ]);
  });

  it("exposes the limits", () => {
    expect(LIMITS).toEqual({
      name: 40,
      when: 300,
      steps: 30,
      stepName: 40,
      arrows: 6,
      outcome: 60,
      reviewRounds: 5,
    });
  });

  it("passes both definition formats", () => {
    for (const version of [1, 2]) {
      const w = gatedTicket();
      w.def.version = version;
      expect(workflowProblems(w, BOTS, []), `version ${version}`).toEqual([]);
    }
  });
});

describe("workflowProblems with gates", () => {
  it("passes the ticket with gates", () => {
    const w = gatedTicket();
    const problems = () => workflowProblems(w, BOTS, []);
    expect(problems()).toEqual([]);
    review(w).verdict = null;
    expect(problems(), "a review step reports a verdict anyway").toEqual([]);
    w.def.steps[0].verdict = { evidence: "none" };
    expect(problems(), "one unlabeled arrow is the passed arrow").toEqual([]);
    w.def.steps[3].verdict = { evidence: "receipt" };
    w.def.steps[3].arrows[1].outcome = " Failed ";
    expect(problems(), "verdicts are matched like outcomes").toEqual([]);
    w.def.steps[3].verdict = { evidence: "receipt", covers_approved: true };
    expect(problems(), "a receipt shows the approved requirements").toEqual([]);
    w.def.steps[3].verdict = { evidence: "receipt", proves: "passes_after" };
    expect(problems(), "a receipt and the commits prove a defect").toEqual([]);
  });

  it("asks an approval step for neither a bot nor instructions", () => {
    const w = gatedTicket();
    expect(approve(w)).toMatchObject({ bot_id: "", instructions: "" });
    const codes = workflowProblems(w, BOTS, []).map((p) => p.code);
    expect(codes).not.toContain("workflowStepNoBot");
    expect(codes).not.toContain("workflowStepInstructionsRequired");
  });

  it("each gate rule has the engine's first refusal", () => {
    type Change = (w: NewWorkflow) => void;
    const approveStep = { step: "Approve" };
    const reviewStep = { step: "Review" };
    const cases: [Change, string, Record<string, string>, string?][] = [
      [
        (w) => (w.def.start = "approve"),
        "workflowApprovalStart",
        {},
        "approve",
      ],
      [
        (w) => approve(w).arrows.pop(),
        "workflowApprovalArrows",
        approveStep,
        "approve",
      ],
      [
        (w) => (approve(w).arrows[0].outcome = "ok"),
        "workflowApprovalArrows",
        approveStep,
        "approve",
      ],
      [
        (w) => (approve(w).arrows[1].to = "done"),
        "workflowApprovalToDone",
        approveStep,
        "approve",
      ],
      [
        (w) => (approve(w).bot_id = "b-plan"),
        "workflowBadDefinition",
        {},
        "approve",
      ],
      [
        (w) => (approve(w).verdict = { evidence: "none" }),
        "workflowBadDefinition",
        {},
      ],
      [
        (w) => (approve(w).independent_of = ["plan"]),
        "workflowBadDefinition",
        {},
      ],
      [
        (w) => (review(w).arrows[0].outcome = "approved"),
        "workflowVerdictArrow",
        { step: "Review", outcome: "approved" },
        "review",
      ],
      [
        (w) => {
          w.def.steps[0].verdict = { evidence: "none" };
          w.def.steps[0].arrows[0].outcome = "planned";
        },
        "workflowVerdictArrow",
        { step: "Plan", outcome: "planned" },
        "plan",
      ],
      [
        (w) => (review(w).review!.maker = "nope"),
        "workflowReviewTarget",
        reviewStep,
        "review",
      ],
      [
        (w) => (review(w).review!.maker = "review"),
        "workflowReviewTarget",
        reviewStep,
      ],
      [
        (w) => (review(w).review!.maker = "approve"),
        "workflowReviewTarget",
        reviewStep,
      ],
      [
        (w) => (review(w).arrows[1].to = "plan"),
        "workflowReviewArrows",
        { step: "Review", maker: "Implement" },
        "review",
      ],
      [
        (w) => review(w).arrows.shift(),
        "workflowReviewArrows",
        { step: "Review", maker: "Implement" },
      ],
      [
        (w) => (review(w).review!.max_rounds = 0),
        "workflowReviewRounds",
        { step: "Review", max: "5" },
        "review",
      ],
      [
        (w) => (review(w).review!.max_rounds = 6),
        "workflowReviewRounds",
        { step: "Review", max: "5" },
      ],
      [
        (w) => (review(w).independent_of = ["nope"]),
        "workflowIndependentTarget",
        reviewStep,
        "review",
      ],
      [
        (w) => (review(w).independent_of = ["review"]),
        "workflowIndependentTarget",
        reviewStep,
      ],
      [
        (w) => (review(w).independent_of = ["approve"]),
        "workflowIndependentTarget",
        reviewStep,
      ],
      [
        (w) => (review(w).verdict = { evidence: "none", covers_approved: true }),
        "workflowCoverageNeedsReceipt",
        reviewStep,
        "review",
      ],
      [
        (w) => (w.def.steps[3].verdict = { evidence: "none", covers_approved: true }),
        "workflowCoverageNeedsReceipt",
        { step: "Test" },
        "test",
      ],
      [
        (w) => (review(w).verdict = { evidence: "none", proves: "fails_first" }),
        "workflowProofNeedsReceipt",
        reviewStep,
        "review",
      ],
      [
        (w) => (w.def.steps[3].verdict = { evidence: "none", proves: "passes_after" }),
        "workflowProofNeedsReceipt",
        { step: "Test" },
        "test",
      ],
    ];
    cases.forEach(([change, code, params, stepId], i) => {
      const w = gatedTicket();
      change(w);
      expect(first(w), `case ${i} ${code}`).toEqual({ code, params });
      if (stepId) {
        const found = workflowProblems(w, BOTS, []).find(
          (p) => p.code === code,
        );
        expect(found?.stepId, `case ${i}`).toBe(stepId);
      }
    });
  });

  it("outlines each arrow of a verdict step that is not a verdict", () => {
    const w = gatedTicket();
    review(w).arrows = [
      arrow("approve", "ok"),
      arrow("implement", "changes_needed"),
      arrow("done", "nope"),
    ];
    const found = workflowProblems(w, BOTS, []).filter(
      (p) => p.code === "workflowVerdictArrow",
    );
    expect(found.map((p) => [p.arrowIndex, p.params.outcome])).toEqual([
      [0, "ok"],
      [2, "nope"],
    ]);
  });

  it("names an unnamed arrow of a verdict step only once", () => {
    const w = gatedTicket();
    review(w).arrows[0].outcome = null;
    expect(workflowProblems(w, BOTS, []).map((p) => p.code)).toEqual([
      "workflowOutcomeRequired",
      "workflowReviewArrows",
    ]);
  });

  it("refuses nothing on the AI companies the bots use", () => {
    const w = gatedTicket();
    review(w).bot_id = "b-plan";
    w.def.steps[0].name = "";
    expect(workflowProblems(w, BOTS, []).map((p) => p.code)).toEqual([
      "workflowStepNameRequired",
    ]);
    const unknown = gatedTicket();
    review(unknown).bot_id = "b-cursor";
    review(unknown).independent_of = ["implement", "plan"];
    expect(workflowProblems(unknown, BOTS, [])).toEqual([]);
  });

  it("leaves the AI companies of a step without a bot to its own problem", () => {
    const w = gatedTicket();
    review(w).bot_id = "gone";
    expect(workflowProblems(w, BOTS, []).map((p) => p.code)).toEqual([
      "workflowStepNoBot",
    ]);
    expect(workflowAdvice(w.def, BOTS)).toEqual([]);
  });

  it("companyProblems lists what a step's own rule breaks", () => {
    const w = gatedTicket();
    expect(companyProblems(w.def, BOTS, review(w))).toEqual([]);
    review(w).bot_id = "b-plan";
    review(w).independent_of = ["implement", "test"];
    expect(companyProblems(w.def, BOTS, review(w))).toEqual([
      {
        code: "workflowSameVendor",
        params: { step: "Review", other: "Implement", vendor: "Anthropic" },
        stepId: "review",
      },
    ]);
    w.def.steps[3].bot_id = "b-cursor";
    const params = companyProblems(w.def, BOTS, review(w)).map((p) => p.params);
    expect(params).toEqual([
      { step: "Review", other: "Implement", vendor: "Anthropic" },
      { step: "Test", bot: "cursor" },
    ]);
  });
});

describe("workflowAdvice", () => {
  const same = (other: string): WorkflowProblem => ({
    code: "workflowSameVendor",
    params: { step: "Review", other, vendor: "Anthropic" },
    stepId: "review",
  });
  const unknown = (step: string, stepId: string): WorkflowProblem => ({
    code: "workflowVendorUnknown",
    params: { step, bot: "cursor" },
    stepId,
  });

  it("advises on every pair a rule names, as the engine does, and refuses none", () => {
    type Change = (w: NewWorkflow) => void;
    const cases: [Change, WorkflowProblem[]][] = [
      [() => {}, []],
      [(w) => (review(w).bot_id = "b-cursor"), [unknown("Review", "review")]],
      [(w) => (w.def.steps[1].bot_id = "b-cursor"), [unknown("Implement", "implement")]],
      [(w) => (review(w).bot_id = "b-plan"), [same("Implement")]],
      [
        (w) => {
          review(w).bot_id = "b-plan";
          review(w).independent_of!.push("plan");
        },
        [same("Implement"), same("Plan")],
      ],
    ];
    cases.forEach(([change, expected], i) => {
      const w = gatedTicket();
      change(w);
      expect(workflowProblems(w, BOTS, []), `case ${i}`).toEqual([]);
      expect(workflowAdvice(w.def, BOTS), `case ${i}`).toEqual(expected);
    });
  });

  it("lists the advice of every step in step order, each once however many rules lead to it", () => {
    const both = gatedTicket();
    review(both).bot_id = "b-plan";
    both.def.steps[3].bot_id = "b-feature";
    both.def.steps[3].independent_of = ["implement"];
    expect(workflowAdvice(both.def, BOTS)).toEqual([
      same("Implement"),
      {
        code: "workflowSameVendor",
        params: { step: "Test", other: "Implement", vendor: "Anthropic" },
        stepId: "test",
      },
    ]);
    const unsure = gatedTicket();
    review(unsure).bot_id = "b-cursor";
    review(unsure).independent_of = ["implement", "plan"];
    expect(workflowAdvice(unsure.def, BOTS), "one bot, two rules").toEqual([unknown("Review", "review")]);
    const checked = gatedTicket();
    checked.def.steps[1].bot_id = "b-cursor";
    checked.def.steps[3].independent_of = ["implement"];
    expect(workflowAdvice(checked.def, BOTS), "Review and Test both check Implement").toEqual([
      unknown("Implement", "implement"),
    ]);
  });

  it("leaves a step to differ from that is not another bot step to its own problem", () => {
    const w = gatedTicket();
    review(w).bot_id = "b-plan";
    review(w).independent_of = ["implement", "approve", "nope"];
    expect(workflowProblems(w, BOTS, []).map((p) => p.code)).toEqual(["workflowIndependentTarget"]);
    expect(workflowAdvice(w.def, BOTS)).toEqual([same("Implement")]);
  });
});

describe("role steps", () => {
  /** The gated ticket whose Implement takes the bot that writes the code, and whose Review takes the bot that
   * reviews it. */
  const byRoles = () => {
    const w = gatedTicket();
    Object.assign(w.def.steps[1], { bot_id: "", role: "writer" });
    Object.assign(review(w), { bot_id: "", role: "reviewer" });
    return w;
  };
  const roles = (writer: string | null, reviewer: string | null = null): DeliveryRoles => ({
    writer,
    reviewer,
    qa: null,
  });

  it("a role step needs no bot, and a pair whose role has no bot yet gets no advice", () => {
    expect(workflowProblems(byRoles(), BOTS, [])).toEqual([]);
    expect(workflowAdvice(byRoles().def, BOTS)).toEqual([]);
    expect(workflowAdvice(byRoles().def, BOTS, roles("b-plan"))).toEqual([]);
    expect(
      workflowAdvice(byRoles().def, BOTS, roles("gone", "b-plan")),
      "a role whose bot left the project has none",
    ).toEqual([]);
  });

  it("a pair with a role step gets advice with the bot chosen for the role", () => {
    const w = byRoles();
    expect(workflowAdvice(w.def, BOTS, roles("b-plan", "b-feature"))).toEqual([
      {
        code: "workflowSameVendor",
        params: { step: "Review", other: "Implement", vendor: "Anthropic" },
        stepId: "review",
      },
    ]);
    expect(workflowAdvice(w.def, BOTS, roles("b-plan", "b-review"))).toEqual([]);
    expect(workflowAdvice(w.def, BOTS, roles("b-cursor", "b-review"))).toEqual([
      {
        code: "workflowVendorUnknown",
        params: { step: "Implement", bot: "cursor" },
        stepId: "implement",
      },
    ]);
    expect(workflowProblems(w, BOTS, []), "advice never refuses the workflow").toEqual([]);
  });

  it("each role rule has the engine's refusal", () => {
    const both = byRoles();
    both.def.steps[1].bot_id = "b-plan";
    expect(first(both)).toEqual({
      code: "workflowStepRoleAndBot",
      params: { step: "Implement" },
    });
    const approval = byRoles();
    approve(approval).role = "qa";
    expect(first(approval)).toEqual({ code: "workflowBadDefinition", params: {} });
  });

  it("two steps of one role that should differ get advice, whatever bot the role has", () => {
    const same = byRoles();
    review(same).role = "writer";
    expect(workflowProblems(same, BOTS, [])).toEqual([]);
    const advice: WorkflowProblem = {
      code: "workflowSameRole",
      params: { step: "Review", other: "Implement", role: "writer" },
      stepId: "review",
    };
    for (const chosen of [null, roles("b-plan", "b-review")]) {
      expect(workflowAdvice(same.def, BOTS, chosen), JSON.stringify(chosen)).toEqual([advice]);
    }
    expect(companyProblems(same.def, BOTS, review(same))).toEqual([advice]);
  });

  it("setWho approval clears the role", () => {
    const def = setWho(byRoles().def, "implement", "approval");
    expect(def.steps[1]).not.toHaveProperty("role");
  });

  it("toFlow shows the bot chosen for a role, and the role of a step without one", () => {
    const bots = [{ id: "b-plan", handle: "plan", color: "#123456" }] as BotView[];
    const { nodes } = toFlow(byRoles().def, bots, [], undefined, roles("b-plan"));
    const data = (id: string) => nodes.find((n) => n.id === id)!.data;
    expect(data("implement")).toMatchObject({ handle: "plan", color: "#123456", role: "writer" });
    expect(data("review")).toMatchObject({ handle: "", role: "reviewer" });
    expect(data("plan")).toMatchObject({ role: null });
  });
});

describe("AI companies", () => {
  it("vendorOf matches the engine on the shared cases", () => {
    expect(vendors.length).toBeGreaterThan(30);
    for (const c of vendors) {
      const vendor = vendorOf(c.provider as Provider, c.model);
      expect(vendor, JSON.stringify(c)).toBe(c.vendor);
    }
  });

  it("vendorName gives the names the user sees", () => {
    expect(["anthropic", "openai", "xai", "google"].map(vendorName)).toEqual([
      "Anthropic",
      "OpenAI",
      "xAI",
      "Google",
    ]);
  });

  it("rosterOf keys each bot's handle and company by its id", () => {
    const bots = [
      { id: "b1", handle: "writer", provider: "claude", model: null },
      { id: "b2", handle: "any", provider: "cursor", model: "auto" },
    ] as BotView[];
    expect([...rosterOf(bots)]).toEqual([
      ["b1", { handle: "writer", vendor: "anthropic" }],
      ["b2", { handle: "any", vendor: null }],
    ]);
  });
});

describe("companyRuleWarnings", () => {
  /** The bots of BOTS as the bot editor has them. */
  const bots = (
    [
      ["b-plan", "claude", null],
      ["b-feature", "claude", "sonnet"],
      ["b-review", "codex", null],
      ["b-testing", "grok", null],
      ["b-cursor", "opencode", "llama-3"],
    ] as const
  ).map(([id, provider, model]) => ({
    id,
    handle: id.slice(2),
    provider,
    model,
  })) as BotView[];
  const bot = (id: string) => bots.find((b) => b.id === id)!;
  const as = (provider: Provider, model = "") => ({ provider, model });
  const flow = (w: NewWorkflow) => ({ name: w.name, def: w.def });
  const settings = (roles: Partial<DeliveryRoles>): DeliverySettings => ({
    repository: "/code/shop",
    base_branch: "main",
    separate_copies: true,
    workflows: [],
    test_command: "",
    test_environment: "",
    browser_qa: false,
    roles: { writer: null, reviewer: null, qa: null, ...roles },
  });
  const warn = (
    id: string,
    draft: { provider: Provider; model: string },
    workflows: NewWorkflow[],
    delivery: DeliverySettings | null = null,
  ) =>
    companyRuleWarnings(bot(id), draft, workflows.map(flow), bots, delivery);
  const texts = (warnings: ReturnType<typeof warn>) =>
    warnings.map((w) => t(w.key, w.params));

  it("names the workflow and both steps when a bot moves to the other one's company", () => {
    const warnings = warn("b-review", as("claude"), [gatedTicket()]);
    expect(warnings).toEqual([
      {
        key: "botForm.companyRuleBreaks",
        params: {
          workflow: "Ticket to merge request",
          step: "Review",
          other: "Implement",
          vendor: "Anthropic",
        },
      },
    ]);
    expect(texts(warnings)).toEqual([
      "Ticket to merge request: Review and Implement would both use Anthropic. Runs go on; a check from another AI company catches more mistakes.",
    ]);
    expect(
      warn("b-feature", as("codex"), [gatedTicket()]).map((w) => w.params),
      "the maker's bot moving to the checker's company",
    ).toEqual([
      {
        workflow: "Ticket to merge request",
        step: "Review",
        other: "Implement",
        vendor: "OpenAI",
      },
    ]);
  });

  it("names nothing for an edit that keeps every company", () => {
    const workflows = [gatedTicket()];
    expect(warn("b-review", as("codex"), workflows), "name or notes").toEqual(
      [],
    );
    expect(warn("b-review", as("codex", "gpt-5"), workflows)).toEqual([]);
    expect(warn("b-feature", as("claude", "opus"), workflows)).toEqual([]);
    expect(
      warn("b-review", as("opencode", "openai/gpt-5"), workflows),
      "another tool, same company",
    ).toEqual([]);
    expect(
      warn("b-plan", as("codex"), workflows),
      "a bot no rule names",
    ).toEqual([]);
    expect(
      warn("b-review", as("grok"), workflows),
      "still another company",
    ).toEqual([]);
  });

  it("does not repeat a rule that was already broken", () => {
    const w = gatedTicket();
    review(w).bot_id = "b-plan";
    w.def.steps[3].independent_of = ["implement"];
    expect(warn("b-feature", as("claude", "opus"), [w])).toEqual([]);
    expect(warn("b-plan", as("claude", "opus"), [w])).toEqual([]);
    expect(texts(warn("b-testing", as("claude"), [w]))).toEqual([
      "Ticket to merge request: Test and Implement would both use Anthropic. Runs go on; a check from another AI company catches more mistakes.",
    ]);
    expect(
      texts(warn("b-feature", as("grok"), [w])),
      "Review is fixed, Test breaks",
    ).toEqual([
      "Ticket to merge request: Test and Implement would both use xAI. Runs go on; a check from another AI company catches more mistakes.",
    ]);
    const unknown = gatedTicket();
    review(unknown).bot_id = "b-cursor";
    expect(
      warn("b-feature", as("codex"), [unknown]),
      "a company that could not be told before",
    ).toEqual([]);
  });

  it("says once when Sonata could not tell the new company", () => {
    const other = { ...gatedTicket(), name: "Fix a bug" };
    const delivery = settings({ writer: "b-feature", reviewer: "b-review" });
    const warnings = warn(
      "b-review",
      as("opencode", "llama-3"),
      [gatedTicket(), other],
      delivery,
    );
    expect(warnings).toEqual([
      { key: "botForm.companyRuleUnknown", params: { bot: "review" } },
    ]);
    expect(texts(warnings)[0]).toContain("@review");
    expect(texts(warnings)[0]).toContain("Delivery setup");
    expect(warn("b-review", as("opencode"), [gatedTicket()])).toEqual(
      warnings,
    );
  });

  it("covers the bots of the Delivery setup", () => {
    const delivery = settings({
      writer: "b-feature",
      reviewer: "b-review",
      qa: "b-testing",
    });
    const warnings = warn("b-testing", as("claude"), [], delivery);
    expect(warnings).toEqual([
      {
        key: "botForm.deliveryRoleBreaks",
        params: { bot: "feature", other: "testing", vendor: "Anthropic" },
      },
    ]);
    expect(texts(warnings)[0]).toContain("Delivery setup");
    expect(
      warn("b-feature", as("codex"), [], delivery).map((w) => w.params),
      "the writer moving to the reviewer's company",
    ).toEqual([{ bot: "feature", other: "review", vendor: "OpenAI" }]);
    expect(
      warn("b-testing", as("claude"), [], null),
      "no Delivery settings",
    ).toEqual([]);
    expect(
      warn("b-testing", as("claude"), [], settings({ qa: "b-testing" })),
      "no bot writes the code",
    ).toEqual([]);
    const broken = settings({ ...delivery.roles, reviewer: "b-plan" });
    expect(
      warn("b-testing", as("claude"), [], broken).map((w) => w.params.other),
      "the reviewer shared the writer's company already",
    ).toEqual(["testing"]);
  });
});

describe("gate editing", () => {
  const write = (): WorkflowDef => ({
    version: 1,
    start: "write",
    steps: [
      step("write", "Write", "b-plan", [arrow("review")]),
      step("review", "Review", "b-review", [arrow("done")]),
    ],
    start_pos: null,
    done_pos: null,
  });
  const named = (def: WorkflowDef): NewWorkflow => ({
    name: "W",
    when_to_use: "",
    def,
  });

  it("applyReview loops back to the reviewed step, labels the way on Passed, and turns on the verdict and the other company", () => {
    const next = applyReview(write(), "review", "write");
    expect(next.steps[1]).toEqual({
      ...write().steps[1],
      arrows: [arrow("done", "passed"), arrow("write", "changes_needed")],
      verdict: { evidence: "none" },
      review: { maker: "write", max_rounds: 3 },
      independent_of: ["write"],
    });
    expect(next.steps[0]).toEqual(write().steps[0]);
    expect(workflowProblems(named(next), BOTS, [])).toEqual([]);
  });

  it("applyReview relabels an arrow already back to the reviewed step", () => {
    const next = applyReview(ticket().def, "review", "implement");
    expect(next.steps[2]).toMatchObject({
      arrows: [arrow("test", "passed"), arrow("implement", "changes_needed")],
      review: { maker: "implement", max_rounds: 3 },
    });
    expect(workflowProblems({ ...ticket(), def: next }, BOTS, [])).toEqual([]);
  });

  it("applyReview moves the loop to another step and keeps the rounds, the lessons, the evidence and the ticks", () => {
    const def = applyReview(write(), "review", "write");
    def.steps[1] = {
      ...def.steps[1],
      verdict: { evidence: "receipt" },
      review: { maker: "write", max_rounds: 5, lessons: true },
    };
    def.steps.push(step("plan", "Plan", "b-feature", [arrow("write")]));
    const next = applyReview(def, "review", "plan");
    expect(next.steps[1]).toMatchObject({
      arrows: [arrow("done", "passed"), arrow("plan", "changes_needed")],
      verdict: { evidence: "receipt" },
      independent_of: ["write", "plan"],
    });
    expect(next.steps[1].review, "and its lessons").toStrictEqual({ maker: "plan", max_rounds: 5, lessons: true });
  });

  it("applyReview with no step stops the review and keeps the rest", () => {
    const def = applyReview(write(), "review", "write");
    const next = applyReview(def, "review", null);
    expect(next.steps[1]).not.toHaveProperty("review");
    expect(next.steps[1]).toMatchObject({
      arrows: def.steps[1].arrows,
      verdict: { evidence: "none" },
      independent_of: ["write"],
    });
  });

  it("setWho approval clears the bot and the checks, and labels or adds the two arrows", () => {
    const def = applyReview(write(), "review", "write");
    def.steps[1].automatic_child_review = true;
    const next = setWho(def, "review", "approval");
    expect(next.steps[1]).toEqual({
      id: "review",
      name: "Review",
      bot_id: "",
      instructions: "Do it.",
      arrows: [arrow("done", "approved"), arrow("write", "changes_requested")],
      pos: null,
      kind: "approval",
    });

    const fresh = setWho(write(), "review", "approval");
    expect(fresh.steps[1].arrows).toEqual([
      arrow("done", "approved"),
      arrow("write", "changes_requested"),
    ]);
    expect(workflowProblems(named(fresh), BOTS, [])).toEqual([]);
  });

  it("setWho approval reuses an arrow back to the step before for Changes requested", () => {
    const def = write();
    def.steps[1].arrows = [arrow("write", "redo"), arrow("done", "ok")];
    expect(setWho(def, "review", "approval").steps[1].arrows).toEqual([
      arrow("write", "changes_requested"),
      arrow("done", "approved"),
    ]);
  });

  it("setWho approval leaves a step nothing leads to without new arrows", () => {
    const def = write();
    def.steps.push(step("lone", "Lone", "b-plan"));
    expect(setWho(def, "lone", "approval").steps[2].arrows).toEqual([]);
  });

  it("setWho approval drops the step from the checks of other steps", () => {
    const def = applyReview(write(), "review", "write");
    const next = setWho(def, "write", "approval");
    expect(next.steps[1]).not.toHaveProperty("review");
    expect(next.steps[1]).not.toHaveProperty("independent_of");
    expect(next.steps[1].verdict).toEqual({ evidence: "none" });
  });

  it("setWho bot makes an approval a bot step again, keeping its arrows", () => {
    const def = setWho(write(), "review", "approval");
    const next = setWho(def, "review", "bot");
    expect(next.steps[1]).not.toHaveProperty("kind");
    expect(next.steps[1].arrows).toEqual(def.steps[1].arrows);
  });

  it("connect names a new arrow of an approval step", () => {
    const def = write();
    def.steps.push(step("ship", "Ship", "b-feature", [arrow("done")]));
    def.steps[1] = {
      ...def.steps[1],
      kind: "approval",
      bot_id: "",
      arrows: [],
    };
    const back = connect(def, "review", "write");
    expect(back.steps[1].arrows).toEqual([arrow("write", "changes_requested")]);
    expect(connect(back, "review", "ship").steps[1].arrows).toEqual([
      arrow("write", "changes_requested"),
      arrow("ship", "approved"),
    ]);
    const on = connect(def, "review", "ship");
    expect(on.steps[1].arrows).toEqual([arrow("ship", "approved")]);
    expect(connect(on, "review", "write").steps[1].arrows[1]).toEqual(
      arrow("write", "changes_requested"),
    );
  });

  it("connect names a new arrow of a verdict step", () => {
    const def = applyReview(write(), "review", "write");
    def.steps[1].arrows = [];
    const back = connect(def, "review", "write");
    expect(back.steps[1].arrows).toEqual([arrow("write", "changes_needed")]);
    expect(connect(back, "review", "done").steps[1].arrows[1]).toEqual(
      arrow("done", "passed"),
    );
    const plain = write();
    plain.steps[0].verdict = { evidence: "none" };
    plain.steps[0].arrows = [];
    expect(connect(plain, "write", "review").steps[0].arrows).toEqual([
      arrow("review", "passed"),
    ]);
  });

  it("removeStep drops the step from the checks of other steps", () => {
    const def = applyReview(write(), "review", "write");
    const next = removeStep(def, "write");
    expect(next.steps[0]).not.toHaveProperty("review");
    expect(next.steps[0]).not.toHaveProperty("independent_of");
  });

  it("moving, tidying and placing keep the gates", () => {
    const w = gatedTicket();
    const gates = (def: WorkflowDef) =>
      def.steps.map((s) => [s.kind, s.verdict, s.review, s.independent_of]);
    const moved = movedTo(w.def, "review", { x: 1, y: 2 });
    expect(gates(tidy(w.def))).toEqual(gates(w.def));
    expect(gates(placeMissing(tidy(w.def)))).toEqual(gates(w.def));
    expect(gates(moved)).toEqual(gates(w.def));
    expect(gates(setOutcome(w.def, "test", 0, "ok"))).toEqual(gates(w.def));
    expect(gates(removeArrow(w.def, "test", 1))).toEqual(gates(w.def));
  });
});

describe("editing", () => {
  it("newStepId takes the first free number and addStep names the step", () => {
    const def = ticket().def;
    expect(newStepId(def)).toBe("s1");
    const next = addStep(def, "b-plan", { x: 5, y: 6 });
    expect(next.steps[next.steps.length - 1]).toMatchObject({
      id: "s1",
      name: "Step 1",
      bot_id: "b-plan",
      pos: { x: 5, y: 6 },
    });
    expect(newStepId(next)).toBe("s2");
    expect(def.steps).toHaveLength(4);
  });

  it("connect from Start replaces the start, and a duplicate is a no-op", () => {
    const def = ticket().def;
    expect(connect(def, "start", "test").start).toBe("test");
    const once = connect(def, "plan", "test");
    expect(once.steps[0].arrows).toEqual([arrow("implement"), arrow("test")]);
    expect(connect(once, "plan", "test")).toEqual(once);
  });

  it("a second arrow makes both need an outcome", () => {
    const w = ticket();
    w.def = connect(w.def, "plan", "test");
    const problems = workflowProblems(w, BOTS, []);
    expect(
      problems
        .filter((p) => p.code === "workflowOutcomeRequired")
        .map((p) => p.arrowIndex),
    ).toEqual([0, 1]);
    w.def = setOutcome(setOutcome(w.def, "plan", 0, "small"), "plan", 1, "big");
    expect(workflowProblems(w, BOTS, [])).toEqual([]);
  });

  it("removeStep drops the arrows into it and clears the start", () => {
    const def = ticket().def;
    const next = removeStep(def, "implement");
    expect(next.steps.map((s) => s.id)).toEqual(["plan", "review", "test"]);
    expect(next.steps[0].arrows).toEqual([]);
    expect(next.steps[1].arrows).toEqual([arrow("test", "approved")]);
    expect(removeStep(def, "plan").start).toBeNull();
  });

  it("removeArrow and movedTo", () => {
    const def = ticket().def;
    expect(removeArrow(def, "review", 0).steps[2].arrows).toEqual([
      arrow("implement", "changes requested"),
    ]);
    expect(movedTo(def, "plan", { x: 1, y: 2 }).steps[0].pos).toEqual({
      x: 1,
      y: 2,
    });
    expect(movedTo(def, "start", { x: 1, y: 2 }).start_pos).toEqual({
      x: 1,
      y: 2,
    });
    expect(movedTo(def, "done", { x: 3, y: 4 }).done_pos).toEqual({
      x: 3,
      y: 4,
    });
  });
});

describe("layout", () => {
  it("tidy places Start above the first step and Done below the last", () => {
    const def = tidy(ticket().def);
    expect(needsLayout(ticket().def)).toBe(true);
    expect(needsLayout(def)).toBe(false);
    const plan = def.steps[0].pos!;
    const test = def.steps[3].pos!;
    expect(def.start_pos!.y).toBeLessThan(plan.y);
    expect(def.done_pos!.y).toBeGreaterThan(test.y);
    expect(def.steps[1].pos!.y).toBeGreaterThan(plan.y);
  });

  it("placeMissing keeps existing positions and places the new step after its predecessor", () => {
    const tidied = tidy(ticket().def);
    const added: WorkflowDef = {
      ...tidied,
      steps: [...tidied.steps, step("s1", "Step 1", "b-plan")],
    };
    added.steps[3] = {
      ...added.steps[3],
      arrows: [...added.steps[3].arrows, arrow("s1", "other")],
    };
    const placed = placeMissing(added);
    expect(placed.steps.slice(0, 4).map((s) => s.pos)).toEqual(
      tidied.steps.map((s) => s.pos),
    );
    expect(placed.start_pos).toEqual(tidied.start_pos);
    const test = tidied.steps[3].pos!;
    expect(placed.steps[4].pos!.y).toBe(test.y + 64 + 80);
    expect(placed.steps[4].pos!.x).toBe(test.x + 200 + 60);
    expect(placed.steps[4].pos!.x).toBeGreaterThan(tidied.done_pos!.x + 120);
    expect(placed.done_pos).toEqual(tidied.done_pos);
    expect(needsLayout(placed)).toBe(false);
  });

  it("placeMissing places a step with no positioned predecessor right of the others", () => {
    const tidied = tidy(ticket().def);
    const added: WorkflowDef = {
      ...tidied,
      steps: [...tidied.steps, step("s1", "Step 1", "b-plan")],
    };
    const placed = placeMissing(added);
    const rightmost = Math.max(
      tidied.start_pos!.x + 120,
      tidied.done_pos!.x + 120,
      ...tidied.steps.map((s) => s.pos!.x + 200),
    );
    expect(placed.steps[4].pos!.x).toBeGreaterThan(rightmost);
    expect(placed.steps[4].pos!.y).toBe(tidied.start_pos!.y);
    expect(placed.steps.slice(0, 4).map((s) => s.pos)).toEqual(
      tidied.steps.map((s) => s.pos),
    );
  });

  it("placeMissing places a missing Done below the lowest node and Start above the start step", () => {
    const tidied = tidy(ticket().def);
    const placed = placeMissing({ ...tidied, start_pos: null, done_pos: null });
    const lowest = Math.max(...tidied.steps.map((s) => s.pos!.y));
    const plan = tidied.steps[0].pos!;
    expect(placed.done_pos!.y).toBeGreaterThan(lowest + 64);
    expect(placed.start_pos!.y + 48).toBeLessThan(plan.y);
    expect(placed.start_pos!.x + 60).toBe(plan.x + 100);
  });
});

describe("the map's view", () => {
  const column = (back: WorkflowStep["arrows"] = []): WorkflowDef => ({
    version: 1,
    start: "a",
    steps: [
      { ...step("a", "A", "b-plan", [arrow("b")]), pos: { x: 0, y: 128 } },
      {
        ...step("b", "B", "b-plan", [arrow("done"), ...back]),
        pos: { x: 0, y: 272 },
      },
    ],
    start_pos: { x: 40, y: 0 },
    done_pos: { x: 40, y: 416 },
  });

  it("mapBounds covers every box with room around", () => {
    expect(mapBounds(column())).toEqual({
      x: -24,
      y: -24,
      width: 200 + 48,
      height: 464 + 48,
    });
  });

  it("mapBounds widens for an arrow back, and its outcome", () => {
    expect(mapBounds(column([arrow("a")])).width).toBe(240 + 48);
    expect(mapBounds(column([arrow("a", "again")])).width).toBe(240 + 64 + 48);
  });

  it("stepCentre is the middle of a step's box", () => {
    expect(stepCentre(column(), "a")).toEqual({ x: 100, y: 160 });
    expect(stepCentre(column(), "nope")).toBeNull();
  });

  const tall = { x: -24, y: -24, width: 248, height: 512 };
  const drawer = { width: 520, height: 240 };

  it("mapViewport shows a narrow diagram at full size, centred across", () => {
    expect(mapViewport(tall, null, drawer)).toEqual({ x: 160, y: 24, zoom: 1 });
  });

  it("mapViewport shrinks a wide diagram to the box's width", () => {
    expect(mapViewport(tall, null, { width: 124, height: 240 })).toEqual({
      x: 12,
      y: 12,
      zoom: 0.5,
    });
  });

  it("mapViewport centres a diagram shorter than the box", () => {
    const short = { x: -24, y: -24, width: 248, height: 100 };
    expect(mapViewport(short, null, drawer).y).toBe(70 + 24);
  });

  it("mapViewport puts the focus in the middle, held within the diagram", () => {
    expect(mapViewport(tall, { x: 100, y: 160 }, drawer).y).toBe(120 - 160);
    expect(mapViewport(tall, { x: 100, y: 0 }, drawer).y).toBe(24);
    expect(mapViewport(tall, { x: 100, y: 440 }, drawer).y).toBe(240 - 488);
  });
});

describe("toFlow", () => {
  const bots = [
    { id: "b-plan", handle: "plan", color: "#123456" },
  ] as BotView[];

  it("maps steps, Start, Done and arrows to nodes and edges", () => {
    const w = ticket();
    const problems = workflowProblems(
      {
        ...w,
        def: {
          ...w.def,
          steps: [
            { ...w.def.steps[0], instructions: "" },
            ...w.def.steps.slice(1),
          ],
        },
      },
      BOTS,
      [],
    );
    const { nodes, edges } = toFlow(tidy(w.def), bots, problems);
    expect(nodes.map((n) => n.id)).toEqual([
      "start",
      "done",
      "plan",
      "implement",
      "review",
      "test",
    ]);
    expect(nodes.map((n) => n.type)).toEqual([
      "start",
      "done",
      "step",
      "step",
      "step",
      "step",
    ]);
    const plan = nodes.find((n) => n.id === "plan")!;
    expect(plan.data).toMatchObject({
      name: "Plan",
      handle: "plan",
      color: "#123456",
      problem: true,
    });
    expect(nodes.find((n) => n.id === "implement")!.data.problem).toBe(false);
    expect(edges.map((e) => e.id)).toContain("start:0");
    const e = edges.find((x) => x.id === "review:0")!;
    expect(e).toMatchObject({
      source: "review",
      target: "test",
      label: "approved",
    });
    expect(edges.find((x) => x.id === "test:0")!.target).toBe("done");
    expect(plan.data.approval).toBe(false);
  });

  it("shows the words of approval and verdict arrows in the user's language", () => {
    const w = gatedTicket();
    const label = (t?: TFunction) => {
      const { edges } = toFlow(w.def, bots, [], t);
      return (id: string) => edges.find((e) => e.id === id)!.label;
    };
    const es = label(tEs);
    const ids = ["review:0", "review:1", "approve:0", "approve:1"];
    expect(ids.map(es)).toEqual([
      "Correcto",
      "Requiere cambios",
      "Aprobado",
      "Cambios solicitados",
    ]);
    expect(es("test:0"), "other steps keep their own words").toBe("passed");
    expect(label(t)("review:1")).toBe("Changes needed");
    expect(label()("review:1")).toBe("changes_needed");
    const { nodes } = toFlow(w.def, bots, []);
    expect(nodes.find((n) => n.id === "approve")!.data.approval).toBe(true);
  });
});

describe("runMapState", () => {
  const visit = (
    ord: number,
    step_id: string,
    n: number,
    outcome: string | null,
    ended: boolean,
  ): Visit =>
    ({
      id: `v${ord}`,
      ord,
      step_id,
      n,
      outcome,
      ended_at: ended ? "2027-01-01T00:00:00Z" : null,
    }) as Visit;

  it("runMapState counts visits and marks the open one", () => {
    const def = ticket().def;
    const state = runMapState(
      def,
      [
        visit(1, "plan", 1, null, true),
        visit(2, "implement", 1, null, true),
        visit(3, "review", 1, "changes requested", true),
        visit(4, "implement", 2, null, true),
        visit(5, "review", 2, null, false),
      ],
      [],
    );
    expect(state.steps).toEqual({
      plan: { visits: 1, current: false },
      implement: { visits: 2, current: false },
      review: { visits: 2, current: true },
    });
    expect([...state.taken].sort()).toEqual([
      "implement:0",
      "plan:0",
      "review:1",
      "start:0",
    ]);
  });

  it("marks the arrow into Done once the last visit ends with it", () => {
    const state = runMapState(
      ticket().def,
      [visit(1, "test", 1, "passed", true)],
      [],
    );
    expect(state.taken.has("test:0")).toBe(true);
  });

  /** Write → Review (passed → Done, changes_needed → Write). */
  const reviewed: WorkflowDef = {
    version: 2,
    start: "write",
    steps: [
      step("write", "Write", "b-plan", [arrow("review")]),
      {
        ...step("review", "Review", "b-review", [
          arrow("done", "passed"),
          arrow("write", "changes_needed"),
        ]),
        verdict: { evidence: "none" },
      },
    ],
    start_pos: null,
    done_pos: null,
  };
  const judged = (
    ord: number,
    step_id: string,
    verdict: Visit["verdict"],
  ): Visit => ({ ...visit(ord, step_id, 1, null, true), verdict });

  it("follows the verdict a verdict step reported", () => {
    const taken = (visits: Visit[]) =>
      [...runMapState(reviewed, visits, []).taken].sort();
    expect(
      taken([judged(1, "write", null), judged(2, "review", "blocked")]),
      "Blocked has no arrow: the run waits for the user",
    ).toEqual(["start:0", "write:0"]);
    expect(
      taken([judged(1, "write", null), judged(2, "review", "passed")]),
    ).toEqual(["review:0", "start:0", "write:0"]);
    expect(
      taken([
        judged(1, "write", null),
        judged(2, "review", "changes_needed"),
        judged(3, "write", null),
      ]),
    ).toEqual(["review:1", "start:0", "write:0"]);
    expect(
      taken([
        judged(1, "write", null),
        judged(2, "review", "blocked"),
        judged(3, "review", "passed"),
      ]),
      "asked again: no arrow, then Passed into Done",
    ).toEqual(["review:0", "start:0", "write:0"]);
  });

  it("marks a review Sonata skipped, which takes its passed arrow, until the step runs again", () => {
    const skipped = (ord: number): Visit => ({ ...judged(ord, "review", "passed"), outcome: "skipped", session_id: null });
    const state = runMapState(reviewed, [judged(1, "write", null), skipped(2)], []);
    expect(state.steps).toEqual({ write: { visits: 1, current: false }, review: { visits: 1, current: false, skipped: true } });
    expect([...state.taken].sort()).toEqual(["review:0", "start:0", "write:0"]);
    const again = runMapState(reviewed, [judged(1, "write", null), skipped(2), judged(3, "write", null), judged(4, "review", "passed")], []);
    expect(again.steps.review).toEqual({ visits: 2, current: false });
  });

  it("follows passed into Done from a review the user went on past with Continue anyway", () => {
    const visits = [judged(1, "write", null), judged(2, "review", "changes_needed")];
    const taken = (overrides: string[]) =>
      [...runMapState(reviewed, visits, overrides).taken].sort();
    expect(taken([]), "changes_needed has no arrow into Done").toEqual([
      "start:0",
      "write:0",
    ]);
    expect(taken(["v2"])).toEqual(["review:0", "start:0", "write:0"]);
    expect(taken(["v1"]), "only the overridden review").toEqual([
      "start:0",
      "write:0",
    ]);
  });
});

const glance = (over: Partial<RunGlance> = {}): RunGlance => ({
  run_id: "r1",
  name: "Flow",
  status: "running",
  step: "Review",
  handle: "review",
  visit: 2,
  pause: null,
  outcomes: [],
  holder: null,
  gated: false,
  round: null,
  independence: null,
  approval: null,
  decision: null,
  role: null,
  send_back: null,
  ...over,
});

describe("glanceLine", () => {
  it("names the step, its bot and the round", () => {
    expect(glanceLine(glance(), t)).toBe("Flow · Review (@review) · round 2");
    expect(glanceLine(glance({ visit: 1 }), t)).toBe("Flow · Review (@review)");
    expect(glanceLine(glance({ step: null, handle: null, visit: 0 }), t)).toBe(
      "Flow",
    );
    expect(glanceLine(glance(), tEs)).toBe("Flow · Review (@review) · ronda 2");
  });

  it("counts a review loop's rounds against its limit", () => {
    const round = { step: "Review", round: 2, max: 3 };
    expect(glanceLine(glance({ round }), t)).toBe(
      "Flow · Review (@review) · round 2 of 3",
    );
    const writing = glance({ step: "Write", handle: "writer", visit: 2, round });
    expect(glanceLine(writing, tEs)).toBe("Flow · Write (@writer) · ronda 2 de 3");
  });
});

describe("pauseText", () => {
  const paused = (
    pause: NonNullable<RunGlance["pause"]>,
    over: Partial<RunGlance> = {},
  ) => glance({ status: "paused", pause, ...over });
  const asked = {
    approval_id: "a1",
    step: "Approve spec",
    instructions: "Check the scope.",
    request_message_id: "m1",
    artifacts: [],
    changed: [],
    removed: [],
    source_step: "Write spec",
    result_message_id: "m0",
  };
  const question = {
    decision_id: "d1",
    step: "Review spec",
    handle: "reviewer",
    question: "Should deleted notes be recoverable?",
    options: [],
    result_message_id: "m2",
  };
  const pair = (now: IndependenceNow): IndependenceView => ({
    step: "Review",
    other: "Write",
    bot: "reviewer",
    other_bot: "writer",
    now,
  });

  it("says what the run waits for, in the user's words", () => {
    const approval = paused(
      { kind: "approval", step_id: "approve" },
      { step: "Approve spec", approval: asked },
    );
    expect(pauseText(approval, t)).toBe("Needs your approval: Approve spec");
    const decision = paused(
      { kind: "decision", step_id: "review", decision_id: "d1" },
      { step: "Review spec", decision: question },
    );
    expect(pauseText(decision, t)).toBe("Review spec needs your decision");
    const rounds = paused(
      { kind: "review_rounds", step_id: "review", rounds: 3 },
      { round: { step: "Review", round: 3, max: 3 } },
    );
    expect(pauseText(rounds, t)).toBe(
      "Changes requested, round 3 of 3. The reviewer still asks for changes.",
    );
    const verdict = paused(
      { kind: "verdict", step_id: "impl", verdict: "blocked" },
      { step: "Implement" },
    );
    expect(pauseText(verdict, t)).toBe("Implement reported Blocked");
    expect(pauseText(verdict, tEs)).toBe(
      "Implement informó el veredicto Bloqueado",
    );
  });

  it("says an earlier version paused a run on two steps' AI companies, and that Check again goes on", () => {
    const independence = (now: IndependenceNow) =>
      paused(
        { kind: "not_independent", step_id: "review", other_step_id: "write" },
        { independence: pair(now) },
      );
    const same = independence({ kind: "same_company", vendor: "Anthropic" });
    expect(pauseText(same, t)).toBe(
      "An earlier version of Sonata paused Review because it and Write both use Anthropic. Sonata no longer waits for this: choose Check again to go on.",
    );
    expect(pauseText(same, tEs)).toBe(
      "Una versión anterior de Sonata pausó Review porque este paso y Write usan los dos Anthropic. Sonata ya no espera por esto: elige Comprobar de nuevo para continuar.",
    );
    const unknown = independence({ kind: "unknown", bot: "writer" });
    expect(pauseText(unknown, t)).toBe(
      "An earlier version of Sonata paused Review because it couldn't tell which AI company @writer uses for Review and Write. Sonata no longer waits for this: choose Check again to go on.",
    );
    expect(pauseText(unknown, tEs)).toBe(
      "Una versión anterior de Sonata pausó Review porque no sabía qué empresa de IA usa @writer para Review y Write. Sonata ya no espera por esto: elige Comprobar de nuevo para continuar.",
    );
    for (const text of [same, unknown].map((g) => pauseText(g, t))) {
      expect(text).not.toMatch(/must|Change one of the bots/);
    }
    const fixed = independence({ kind: "fixed" });
    expect(pauseText(fixed, t)).toBe(
      "Review and Write now use different AI companies. Choose Check again to go on.",
    );
    expect(pauseText(fixed, tEs)).toBe(
      "Review y Write ya usan empresas de IA distintas. Elige Comprobar de nuevo para continuar.",
    );
  });

  describe("when a bot of the two steps was removed", () => {
    const gone = (removed: Partial<IndependenceView>, role: RunGlance["role"] = null) =>
      paused(
        { kind: "not_independent", step_id: "review", other_step_id: "write" },
        { independence: { ...pair({ kind: "unknown", bot: "" }), ...removed }, role },
      );

    it("says the run can't go on, without Check again, when the paused step's own bot is gone for good", () => {
      // Check again would only pause it again as bot_missing: no Delivery role gives the step another bot.
      const own = gone({ bot: "" });
      expect(pauseText(own, t)).toBe(
        "The bot for Review was removed, so this run can't go on. Stop it, then start the task again once Review has a bot.",
      );
      expect(pauseText(own, tEs)).toBe(
        "Se eliminó el bot de Review, así que esta ejecución no puede continuar. Detenla y vuelve a iniciar la tarea cuando Review tenga un bot.",
      );
      expect(checksAgain(own)).toBe(false);
    });

    it("asks for another bot in Delivery setup, then Check again, when the paused step takes its bot from a role", () => {
      const role = gone({ bot: "" }, "reviewer");
      expect(pauseText(role, t)).toBe(
        "The bot chosen for “Reviews the code” was removed. Choose another in Delivery setup, then Check again.",
      );
      expect(checksAgain(role)).toBe(true);
    });

    it("says Check again goes on when the other step's bot is gone, since the paused step still has its own", () => {
      const earlier =
        "An earlier version of Sonata paused Review over the AI companies of its bots. Sonata no longer waits for this: choose Check again to go on.";
      for (const role of [null, "reviewer"] as const) {
        const other = gone({ other_bot: "" }, role);
        expect(pauseText(other, t), String(role)).toBe(earlier);
        expect(pauseText(other, t)).not.toContain("can't go on");
        expect(checksAgain(other), String(role)).toBe(true);
      }
      expect(pauseText(gone({ other_bot: "" }), tEs)).toBe(
        "Una versión anterior de Sonata pausó Review por las empresas de IA de sus bots. Sonata ya no espera por esto: elige Comprobar de nuevo para continuar.",
      );
    });

    it("names no bot, and offers Check again for every other pause on two steps' AI companies", () => {
      const all = [gone({ bot: "" }), gone({ other_bot: "" }), gone({ other_bot: "" }, "reviewer"), gone({ bot: "" }, "reviewer")];
      for (const text of all.map((g) => pauseText(g, t))) expect(text).not.toContain("@");
      const others: IndependenceNow[] = [
        { kind: "same_company", vendor: "Anthropic" },
        { kind: "unknown", bot: "writer" },
        { kind: "fixed" },
      ];
      for (const now of others) expect(checksAgain(gone({ now })), now.kind).toBe(true);
    });
  });

  it("tells the user to choose another bot in Delivery setup when a role step's bot was removed", () => {
    const missing = paused(
      { kind: "bot_missing", step_id: "write" },
      { step: "Write", role: "reviewer" },
    );
    expect(pauseText(missing, t)).toBe(
      "The bot chosen for “Reviews the code” was removed. Choose another in Delivery setup, then Check again.",
    );
    expect(pauseText(missing, tEs)).toBe(
      "Se eliminó el bot elegido para «Revisa el código». Elige otro en la configuración de entrega y luego pulsa Comprobar de nuevo.",
    );
    expect(
      pauseText(
        paused({ kind: "bot_missing", step_id: "write" }, { step: "Write" }),
        t,
      ),
    ).toBe("Step Write has no bot");
  });

  it("keeps the texts of the earlier pauses, and says nothing while the run goes on", () => {
    expect(
      pauseText(paused({ kind: "visit_cap", step_id: "review" }), t),
    ).toBe("Review has run as many times as it can");
    expect(
      pauseText(paused({ kind: "no_result", step_id: "review" }), t),
    ).toBe("Review ended without choosing an outcome");
    expect(pauseText(glance(), t)).toBe("");
  });
});
