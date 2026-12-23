// The same native boundary as ui-bench, with a small, fixed launch project.
import { invoke as fallback } from "../ui-bench/mock.js";
import { data } from "../ui-bench/data.js";
export * from "../ui-bench/mock.js";

const now = "2026-06-08T10:00:00Z";
const scene = location.search.slice(1);
const result = ["preorders", "waitlist"].includes(scene);
const preorder = scene === "preorders";
const brief = "Prepare the launch copy for Tempo, our portable speaker. Update the website and review everything before release.";
const question = "Should we open preorders or collect waitlist registrations?";
const action = preorder ? "Preorder Tempo" : "Join the waitlist";
const check = preorder ? "A test order reached checkout." : "A test signup received its confirmation email.";
const tasks = [
  ["Update the launch page", "Web", "working", "Building the mobile layout and speaker gallery"],
  ["Write the launch email", "Writer", "working", "Drafting the subject line and preview text"],
  ["Choose a launch offer", "Master", "needs_you", question],
  ["Review the press kit", "Editor", "needs_you", "Include the studio photos or just the outdoor set?"],
  ["Prepare the launch copy", "Writer", "finished", "Product story, headline and specs are ready for the website."],
  ["Check the speaker photos", "Design", "finished", "Six images cropped for desktop and mobile."],
  ["Launch Tempo", "Master", "working", "Coordinating copy, website and review"],
];
if (result) {
  tasks.splice(0, tasks.length,
    ["Launch Tempo", "Master", "finished", "Launch copy, website and final review complete."],
    ["Review the launch page", "Editor", "finished", check],
    ["Update the launch page", "Web", "finished", "Added “" + action + "” to the launch page."],
    tasks[4]);
}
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
  const lines = result ? [
    brief, question, preorder ? "Open preorders." : "Start a waitlist.",
    "**Tempo is ready for launch.**\n\n- Wrote the product story and launch email.\n- Updated the website with **" + action + "**.\n- Checked the mobile and desktop layouts. " + check,
  ] : session.title === "Launch Tempo" ? [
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

const step = (id, name, bot, arrows) => ({ id, name, bot_id: bot ? bots[bot].id : "", instructions: name,
  pos: null, arrows: arrows.map(([to, outcome = null]) => ({ to, outcome })) });
const workflow = { project_id: "default", id: "launch", name: "Launch review", when_to_use: "Prepare and approve a product launch.",
  def: { version: 1, start: "draft", start_pos: null, done_pos: null, steps: [
    step("draft", "Prepare copy", 1, [["review"]]),
    step("review", "Review copy", 3, [["approve", "Ready"], ["revise", "Revise"]]),
    step("revise", "Revise copy", 1, [["review"]]),
    { ...step("approve", "Final approval", null, [["done", "approved"], ["revise", "changes_requested"]]), kind: "approval" },
  ] } };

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
    case "browser_open": case "browser_show": return { title: "Tempo", url: "https://tempo.example/", loading: false };
    default: return fallback(cmd, args);
  }
}
