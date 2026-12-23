// The same native boundary as ui-bench, with a small, fixed launch project.
import { invoke as fallback } from "../ui-bench/mock.js";
import { data } from "../ui-bench/data.js";
export * from "../ui-bench/mock.js";

const now = "2026-06-08T10:00:00Z";
const brief = "Prepare the launch copy for Tempo, our portable speaker. Update the website and review everything before release.";
const question = "Should we open preorders or collect waitlist registrations?";
const tasks = [
  ["Update the launch page", "Web", "working", "Building the mobile layout and speaker gallery"],
  ["Write the launch email", "Writer", "working", "Drafting the subject line and preview text"],
  ["Choose a launch offer", "Master", "needs_you", question],
  ["Review the press kit", "Editor", "needs_you", "Include the studio photos or just the outdoor set?"],
  ["Prepare the launch copy", "Writer", "finished", "Product story, headline and specs are ready for the website."],
  ["Check the speaker photos", "Design", "finished", "Six images cropped for desktop and mobile."],
  ["Launch Tempo", "Master", "working", "Coordinating copy, website and review"],
];
const { projects, bots, sessions, items, msg } = data(tasks.length);
projects.splice(1);
projects[0].name = "Tempo";
projects[0].master_id = bots[0].id;
const roles = ["Master", "Writer", "Web", "Editor", "Design"];
bots.splice(roles.length);
bots.forEach((bot, i) => Object.assign(bot, {
  display_name: roles[i], handle: roles[i].toLowerCase(), model: null,
  color: ["#8462fa", "#f7ab39", "#3cc99b", "#fc7985", "#58acff"][i],
  provider: ["claude", "grok", "codex", "claude", "opencode"][i],
}));
Object.assign(bots[3], {
  model: "opus",
  instructions: "You are the editor for the Tempo launch.\n\nCheck every claim against the product specs. Keep sentences short and the tone friendly. When something needs work, say exactly what to change and why.",
});
items.splice(tasks.length);
sessions.splice(tasks.length);
const activity = tasks.map(([title, role, state, text], i) => {
  const session = sessions[i], id = session.id;
  const waiting = state === "needs_you", done = state === "finished";
  const at = new Date(Date.parse(now) - (i + 1) * 180000).toISOString();
  Object.assign(session, {
    title, open_request_id: null, bot_id: bots[roles.indexOf(role)].id, status: state === "working" ? "working" : "idle",
    last_activity_at: at, waiting_since: waiting ? at : null, waiting_question_id: waiting ? id : null,
    waiting_options: !waiting ? [] : role === "Master" ? ["Open preorders", "Start a waitlist"] : ["Both sets", "Outdoor only"],
  });
  Object.assign(items[i], { title, instructions: role === "Master" ? brief : text, state,
    outcome: done ? "succeeded" : null, finished_at: done ? at : null, result_message_id: done ? "msg3" : null });
  return { session_id: id, queued: 0, working_on: state === "working" ? { text, at } : null,
    question: waiting ? text : null, last_reply: done ? { text, at, message_id: "msg3", files: [] } : null };
});

function conversation(id) {
  const session = sessions.find(s => s.id === id);
  const lines = session.title === "Launch Tempo" ? [
    brief, "I’ll start with the copy. Once that’s ready, Web can update the page and Editor can review the whole launch.",
    "Keep the headline short and focus on portability.", "I’ll use **Big sound. Small footprint.** on the website and in the launch email.",
  ] : [
    "Show me the Tempo launch page.", "The page is ready to preview. I’ve put the signup below the product specs.",
    "Move the waitlist button above the speaker so people can see it on smaller screens.",
    "I moved **Join the waitlist** directly under the headline. It’s visible without scrolling, even on a phone.",
  ];
  return lines.map((body, i) => ({ ...msg(i, id), body, created_at: new Date(Date.parse(now) - (5-i)*60000).toISOString(),
    sender: i%2 ? session.bot_id : "user", recipient: i%2 ? "user" : session.bot_id,
    sender_session: i%2 ? id : null, recipient_session: i%2 ? null : id }));
}

const features = ["Launch copy", "Speaker photography", "Tempo website", "Final review", "Press outreach", "Retail displays", "Summer campaign"]
  .map((title, i) => ({ title, id: String(i), description: "", priority: i < 4 ? 1 : 2,
    position: i < 2 ? "now" : i < 4 ? "next" : "later", milestone: null, target: null, starts: null,
    dependencies: i === 2 ? ["0", "1"] : i === 3 ? ["2"] : [], updated_at: now }));
const deliveries = features.slice(0, 3).map(({ id, title }) => ({ id, title, feature: id, run: id, state: "working" }));
const runs = deliveries.map(({ id, title }, i) => ({ id, name: title, delivery: id, started: now,
  status: i === 2 ? "paused" : "running", pause: i === 2 ? "waiting" : null }));
const plans = deliveries.slice(0, 2).map(({ id, title }) => ({ id, title, run: id, delivery: id,
  status: "running", done: 2, total: 3, date: now }));
const specs = runs.slice(0, 2).map(({ id, name }) => ({ run: id, name, status: "approved", current: true, date: now,
  requirements: [0,1,2,3].map(i => ({ key: id+"-"+i, label: name, planned: true, implemented: i<3, verified: i<2, parts: [] })) }));

const step = (id, name, bot, instructions, arrows, rules = {}) => ({ id, name, bot_id: bot ? bots[bot].id : "", instructions,
  pos: null, arrows: arrows.map(([to, outcome = null]) => ({ to, outcome })), ...rules });
// Keep these steps in line with the interactive workflow in site/index.html.
const def = { version: 1, start: "write", start_pos: null, done_pos: null, steps: [
  step("write", "Write the copy", 1, "Write the headline, product story and specs for the launch page.", [["review"]]),
  step("review", "Review the copy", 3, "Check the copy against the product specs and our style guide. Say exactly what to change.",
    [["page", "passed"], ["write", "changes_needed"]],
    { verdict: { evidence: "none" }, review: { maker: "write", max_rounds: 3 }, independent_of: ["write"] }),
  step("page", "Build the page", 2, "Put the approved copy on the launch page. Check it on a phone and a desktop.", [["approval"]]),
  step("approval", "Your approval", null, "Read the page and try the button.",
    [["done", "approved"], ["page", "changes_requested"]], { kind: "approval" }),
] };
const workflow = { project_id: "default", id: "launch", name: "Launch page", when_to_use: "Write, review and build a product page.", def };

// One run: the editor asks for changes once, then the page waits for approval.
const visits = [["write"], ["review", "changes_needed"], ["write"], ["review", "passed"], ["page"], ["approval"]]
  .map(([step_id, verdict = null], ord, all) => {
    const at = minutes => new Date(Date.parse(now) - minutes * 60000).toISOString();
    return { id: "visit" + ord, run_id: "2", ord, step_id, n: all.slice(0, ord + 1).filter(v => v[0] === step_id).length,
      session_id: null, request_message: "", result_message: null, outcome: null, verdict, reminded: false,
      started_at: at(24 - ord * 4), ended_at: step_id === "approval" ? null : at(20 - ord * 4) };
  });
const run = { project_id: "default", id: "2", workflow_id: "launch", name: "Launch page", def, request: brief, request_files: [],
  opener_session: null, request_by: null, root_session: null, status: "paused", pause: { kind: "approval", step_id: "approval" },
  extra_visits: {}, created_at: visits[0].started_at, ended_at: null };
const view = { run, visits, overrides: [] };
const glance = { run_id: "2", name: run.name, status: "paused", step: "Your approval", handle: null, visit: 1, pause: run.pause,
  outcomes: [], holder: null, gated: false, round: null, independence: null, decision: null, role: null, send_back: null,
  approval: { approval_id: "approval", step: "Your approval", instructions: "Read the page and try the button.",
    request_message_id: "", artifacts: [], changed: [], removed: [], source_step: "Build the page", result_message_id: null } };
const providers = ["claude", "codex", "grok", "opencode", "antigravity"]
  .map(provider => ({ provider, path: "/usr/local/bin/" + provider, version: null, logged_in: true }));

export async function invoke(cmd, args) {
  switch (cmd) {
    case "list_projects": return projects;
    case "list_bots": return bots;
    case "list_work_items": return items;
    case "list_sessions": return sessions;
    case "session_activity": return activity.filter(a => args.sessionIds.includes(a.session_id));
    case "get_session_messages": return conversation(args.sessionId);
    case "project_hub": return { runs, plans, reviews: [], specs };
    case "project_roadmap": return { features, milestones: [], deliveries };
    case "receipt_records": return [];
    case "list_workflows": return [workflow];
    case "get_workflow_run": return view;
    case "run_detail": return { view, glance, approvals: [], decisions: [] };
    case "workflow_history": return [{ id: "2", workflow: "launch", name: run.name, status: "paused", started: run.created_at,
      ended: null, delivery: null, pause: "approval", request: brief, step: "Your approval", bot: null, round: null }];
    case "detect_providers": return providers;
    case "effort_levels": return ["low", "medium", "high"];
    case "browser_open": case "browser_show": return { title: "Tempo", url: "https://tempo.example/", loading: false };
    default: return fallback(cmd, args);
  }
}
