"use strict";
const KEY = "__KEY__";
const $ = id => document.getElementById(id);
// Names come from other people: only ever as text, never as HTML.
const el = (tag, text, cls) => {
  const e = document.createElement(tag);
  if (text !== undefined) e.textContent = text;
  if (cls) e.className = cls;
  return e;
};
const button = (text, click, cls) => {
  const b = el("button", text, cls);
  b.type = "button";
  b.onclick = click;
  return b;
};
const say = (text, bad) => {
  $("message").textContent = text;
  $("message").className = bad ? "bad" : "soft";
};
async function api(path, words) {
  const r = await fetch(path, { method: words ? "POST" : "GET", headers: { "X-Key": KEY }, body: words && JSON.stringify(words) });
  const text = await r.text();
  // This page is from before the program was started again. A new one has the new key.
  if (r.status === 401) { location.reload(); throw new Error(""); }
  // The program is ending, and its window with it. A tab in a browser may stay.
  if (r.status === 410) { window.close(); throw new TypeError(""); }
  if (!r.ok) throw new Error(text);
  return text;
}
// Does something and says how it went. True if it worked.
async function act(...words) {
  try {
    const text = await api("/api/do", words.map(String));
    if (text) say(text);
    refresh();
    return true;
  } catch (e) { say(e instanceof TypeError ? GONE : e.message, true); return false; }
}
// A row of buttons of which one is pressed.
const choice = (label, options, value, pick) => {
  const row = el("div", undefined, "row"), box = el("div", undefined, "choice");
  box.setAttribute("role", "group");
  box.setAttribute("aria-label", label);
  box.append(...options.map(([v, text]) => {
    const b = button(text, () => pick(v));
    b.setAttribute("aria-pressed", String(v) === String(value));
    return b;
  }));
  row.append(el("span", label, "name"), box);
  return row;
};
// Replaces what is in there, unless it is the same or somebody is using it right now.
const drawn = {};
const draw = (id, data, make) => {
  const text = JSON.stringify(data);
  if (drawn[id] === text || ($(id).contains(document.activeElement) && document.activeElement.matches("select,input"))) return;
  drawn[id] = text;
  $(id).replaceChildren(...make());
};
const when = seconds => new Date(seconds * 1000).toLocaleString([], { dateStyle: "short", timeStyle: "short" });

const RULES = [
  ["briefing", "Who hears whom in the briefing", [["side", "Own side"], ["squad", "Own squad"], ["channel", "Own channel"]], r => r.briefing],
  ["only", "Voice during a mission", [["false", "Follows the mission"], ["true", "Everyone stays in the channels"]], r => r.channels_only],
  ["quality", "Voice quality", [["0", "Low"], ["1", "Standard"], ["2", "High"], ["3", "Highest"]], r => r.quality],
];
// The buttons an admin has for somebody. `run` does it.
const powers = (who, name, muted, locked, here, channels, run) => {
  const out = [];
  const mute = button(muted ? "Unmute" : "Mute", () => run(muted ? "unmute" : "mute", who));
  if (locked) { mute.disabled = true; mute.title = "Muted by the super admin"; }
  out.push(mute);
  if (here) {
    const move = el("select");
    move.setAttribute("aria-label", `Move ${name}`);
    move.append(new Option("Move to…", ""), ...channels.map(c => new Option(c.name, c.id)));
    move.onchange = () => { if (move.value) run("move", who, move.value); move.blur(); };
    out.push(move);
    out.push(button("Kick", () => { const why = prompt(`Kick ${name}? They can come back.\nReason (optional):`, ""); if (why !== null) run("kick", who, why); }));
  }
  out.push(button("Ban", () => { const why = prompt(`Ban ${name} from this voice server, until you lift it?\nReason (optional):`, ""); if (why !== null) run("ban", who, why); }));
  return out;
};
const banList = (bans, run, all) => bans.length ? bans.map(b => {
  const li = el("li", undefined, "row");
  const lift = button("Lift the ban", () => run("unban", b.who));
  lift.disabled = b.by_super && !all;
  li.append(el("strong", b.name || b.who), el("span", `${b.who}${b.reason ? `, “${b.reason}”` : ""}, by ${b.by}, ${when(b.at)}`, "soft small grow"), lift);
  return li;
}) : [el("li", "Nobody is banned.", "soft")];

// Calls `load` again and again, more often while somebody looks.
let refresh = () => {};
const keepLoading = (load, every) => {
  let running = false, again = false, lost = 0;
  refresh = async () => {
    if (running) { again = true; return; }
    running = true;
    try { await load(); lost = 0; } catch (e) {
      if (e instanceof TypeError) {
        gone();
        // It ended without a word. Once could be a hiccup, for example after standby.
        if (lost && Date.now() - lost > 1500) window.close();
        lost ||= Date.now();
      } else if (e.message) say(e.message, true);
    }
    running = false;
    if (again) { again = false; refresh(); }
  };
  let last = 0;
  setInterval(() => { const now = Date.now(); if (now - last >= (document.hidden ? 3000 : every)) { last = now; refresh(); } }, 100);
  refresh();
};
