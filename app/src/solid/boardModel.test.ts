import { createRoot, flush } from "solid-js";
import { expect, test, vi } from "vitest";
import { api, type SessionView, type WorkItem } from "../api";
import { taskExecution } from "../workItems";
import { createProjectStore } from "./stores";
import { createBoardModel } from "./boardModel";

const session = (id: string) => ({
  project_id: "a", id, bot_id:"b", status:"working", archived_at:null, opened_by:null,
  waiting_since:null, last_activity_at:"2026-01-01", created_at:"2026-01-01",
} as SessionView);
function item(id: string, parent_id: string | null = null): WorkItem {
  return { id, title:id, project_id:"a", session_ids:[id], primary_session_id:id, parent_id,
    state:"working", depends_on:[], archived_at:null, created_at:"2026-01-01" } as unknown as WorkItem;
}

test("500 tasks stay independent through typing, background events, status changes, refresh and removal", () => {
  const compute = vi.fn(taskExecution);
  const items = Array.from({length:500}, (_, i) => item(String(i)));
  const { dispose, project, model } = createRoot(dispose => {
    const project = createProjectStore("a", vi.fn(), {...api, listWorkItems: async () => items});
    const model = createBoardModel(project, () => false, () => [], {activity:{},glances:{},attention:{}}, compute);
    return { dispose, project, model };
  });
  const read = () => model.rows().map(row => row.execution()?.kind);
  try {
    project.items.replace(items);
    project.dispatch({ type: "sessions_loaded", sessions: items.map(w => session(w.id)) });
    flush();
    expect(read()).toHaveLength(500);
    compute.mockClear();
    for(let i=0;i<30;i++) {
      project.updateDraft("0", draft => ({ ...draft, text:draft.text+"x" }));
      flush(); read();
    }
    project.receive({type:"session_status", project_id:"other", session_id:"42",bot_id:"b",status:"idle"});
    project.items.replace(items.map(w => ({ ...w, session_ids: [...w.session_ids] })));
    flush(); read();
    expect(compute).not.toHaveBeenCalled();
    project.receive({type:"session_status", project_id:"a", session_id:"42",bot_id:"b",status:"starting"});
    flush();
    expect(read()[42]).toBe("starting");
    expect(compute.mock.calls.map(([w]) => w.id)).toEqual(["42"]);
    project.items.replace(items.slice(1)); flush();
    expect(model.forSession("0")).toBeUndefined();
    expect(read()).toHaveLength(499);
  } finally { dispose(); }
});

test("indexes prerequisites, session ownership and direct progress at arbitrary depth", () => {
  const { dispose, project, model } = createRoot(dispose => {
    const project = createProjectStore("a", vi.fn());
    const model = createBoardModel(project, () => false, () => [], { activity:{}, glances:{}, attention:{} });
    return { dispose, project, model };
  });
  try {
    const rows = [item("p"), item("c","p"), item("g","c"), item("leaf","g")];
    rows[2].depends_on = ["p"];
    rows[3].state = "finished";
    rows[3].session_ids.push("helper");
    project.items.replace(rows);
    flush();
    expect(model.forSession("helper")?.id).toBe("leaf");
    expect(model.relations().dependents.get("p")).toEqual(["g"]);
    expect(model.byId().get("p")?.progress()).toEqual({total:1, finished:0, unsuccessful:0});
    expect(model.byId().get("g")?.progress()).toEqual({total:1, finished:1, unsuccessful:0});
  } finally { dispose(); }
});
