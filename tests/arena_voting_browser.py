"""No-credit regression test. Run with Python Playwright + Chromium installed.

    python tests/arena_voting_browser.py [path/to/TAREXEN.html]

Tests use real message rendering, click handlers, and isolated browser storage.
Every external request is blocked; no real provider account is used.
"""
import os
import sys
from pathlib import Path
from playwright.sync_api import sync_playwright

html = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[1] / "TAREXEN.html"
html = html.resolve()

SETUP = """(specs) => {
  state.agents = specs.map((s, i) => ({
    id: "fake-" + i, provider: "test", model: s.model, label: "Synthetic " + i
  }));
  state.team = {mode: "solo", members: []};
  const c = {id:"test-thread", title:"Test", notes:[], messages:[]};
  state.conversations = [c]; state.activeId = c.id;
  state.arena = {ratings:{}, votes:{}, total:0};
  saveArena();
  c.messages = specs.map((s, i) => ({
    role:"assistant", content: s.error ? "" : "Fake response " + i,
    agent:state.agents[i].label, agentId:state.agents[i].id, model:s.model,
    _live:!!s.live, error:s.error ? {status:500,message:"Synthetic failure",provider:"test"} : undefined,
    arena:{round:"synthetic-round", letter:"ABCD"[i], category:"code", revealed:false}
  }));
  saveConversations(); renderThread();
}"""
SUMMARY = """() => ({
  total:state.arena.total,
  stored:store.get("tarexen.arena",{}).total,
  ratings:state.arena.ratings.code||{},
  votes:state.arena.votes.code||{},
  revealed:activeConv().messages.map(m=>!!m.arena.revealed)
})"""

def check(page, condition, label):
    assert condition, label
    print("PASS:", label, flush=True)

def setup(page, specs):
    page.evaluate(SETUP, specs)

with sync_playwright() as p:
    executable = os.getenv("CHROMIUM_EXECUTABLE") or None
    browser = p.chromium.launch(executable_path=executable, headless=True, args=["--no-sandbox"])
    for viewport in ({"width":1280,"height":720}, {"width":390,"height":844}):
        print("Viewport", viewport, flush=True)
        context = browser.new_context(viewport=viewport)
        # Permit local file loading, block external provider/helper/catalog requests.
        context.route("**/*", lambda route: route.continue_() if route.request.url.startswith(("file:", "data:", "blob:")) else route.abort())
        page = context.new_page()
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.goto(html.as_uri(), wait_until="domcontentloaded")
        page.wait_for_function("typeof state !== 'undefined' && !!state.arena")
        buttons = page.get_by_role("button", name="This one's best", exact=True)
        def summary(): return page.evaluate(SUMMARY)
        def untouched(): return summary()["total"] == summary()["stored"] == 0 and not any(summary()["revealed"])
        setup(page,[{"model":"alpha"},{"model":"beta","live":True}])
        check(page, buttons.count()==0, "No voting button before all replies finish")
        check(page, page.get_by_text("Waiting for all answers…",exact=True).count()==2, "Waiting status is visible")
        page.evaluate("voteArena(0)")
        check(page, untouched(), "Direct early handler call cannot vote or reveal")
        page.evaluate("activeConv().messages[1]._live=false; renderThread()")
        check(page, buttons.count()==2, "Both completed distinct models can be voted on")
        buttons.nth(0).click()
        x=summary()
        check(page,x["total"]==x["stored"]==1 and x["revealed"]==[True,True] and x["ratings"]=={"test:alpha":1016,"test:beta":984}, "Real button click records exactly one expected vote and reveals both")
        page.evaluate("voteArena(0); voteArena(1)")
        check(page,summary()==x,"Repeated clicks cannot record a second vote")

        setup(page,[{"model":"alpha"},{"model":"beta","live":True}])
        page.evaluate("voteArena(0)")
        page.evaluate("Object.assign(activeConv().messages[1], {_live:false,error:{status:500,message:'Synthetic failure',provider:'test'}}); renderThread()")
        check(page,buttons.count()==0 and page.get_by_text("No vote — fewer than two models completed",exact=True).count()==2,"A failed reply cannot be scored against a lone success")
        page.evaluate("voteArena(0)")
        check(page,untouched() and page.locator("#toast").inner_text().startswith("No vote recorded"),"Failure leaves ratings and names unchanged and reports the truth")

        setup(page,[{"model":"alpha"},{"model":"alpha"}])
        check(page,buttons.count()==0,"Two sessions of the same model are not two distinct models")
        page.evaluate("voteArena(0)")
        check(page,untouched(),"Duplicate-only round cannot record a vote")

        setup(page,[{"model":"alpha"},{"model":"beta"},{"model":"beta"},{"model":"gamma","error":True}])
        check(page,buttons.count()==3,"Two distinct successful models remain eligible when another failed")
        page.evaluate("voteArena(3)")
        check(page,untouched(),"Failed answer cannot be a winner")
        buttons.nth(0).click()
        x=summary()
        check(page,x["total"]==1 and x["ratings"]=={"test:alpha":1016,"test:beta":984} and x["votes"]["test:beta"]["played"]==1,"Duplicates count once and failed model is not penalized")
        # Exercise the real parallel dispatcher with a controlled fake transport.
        setup(page,[{"model":"alpha"},{"model":"beta"},{"model":"gamma"}])
        page.evaluate("""() => {
          activeConv().messages = [];
          window.fakeResolvers = {};
          runTurn = ({agent,onDelta}) => new Promise((resolve,reject) => {
            onDelta({content:"Partial " + agent.model});
            window.fakeResolvers[agent.model] = {resolve,reject};
          });
          window.testRound = parallelAnswers(activeConv(), state.agents, {arena:true,category:"code"});
        }""")
        page.evaluate("""() => {
          for (const model of ["alpha","beta"]) fakeResolvers[model].resolve({content:"Complete " + model,reasoning:"",usage:{}});
        }""")
        page.wait_for_function("activeConv().messages.filter(m=>!m._live).length===2")
        check(page,buttons.count()==0,"Actual parallel dispatcher keeps vote hidden with one stream pending")
        page.evaluate("""() => {
          const c=activeConv();
          c.messages = c.messages.filter(m=>m.model!=="gamma");
          renderThread();
          voteArena(0);
        }""")
        check(page,buttons.count()==0 and untouched(),"Removing a pending reply cannot open a running round")
        page.evaluate("""async () => {
          fakeResolvers.gamma.reject(new Error("Synthetic failure"));
          await testRound;
          renderThread();
        }""")
        check(page,buttons.count()==2,"Voting opens after actual parallel round settles")
        buttons.nth(0).click()
        check(page,summary()["total"]==1,"Completed parallel round records one vote")
        setup(page,[{"model":"alpha"},{"model":"beta"}])
        page.evaluate("""async () => {
          activeConv().messages = [];
          // Mock only provider connectivity and transport for a no-credit run.
          teamMembers = () => state.agents;
          state.team.mode = "arena";
          memoryContext = async () => "";
          runTurn = async ({agent}) => {
            if (agent.model === "beta") throw new Error("Synthetic failure");
            return {content:"Complete alpha",reasoning:"",usage:{}};
          };
          await runTeam("Test the arena");
        }""")
        check(page,buttons.count()==0 and page.locator("#toast").inner_text().startswith("No vote recorded"),"Full Team arena reports no vote after a single successful reply")
        check(page, page.evaluate("state.arena.total===0 && store.get('tarexen.arena',{}).total===0"),"Team arena failure preserves vote history")
        check(page,not errors,"No uncaught browser errors")
        context.close()
    browser.close()
