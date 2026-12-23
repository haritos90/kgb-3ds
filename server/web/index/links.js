// Links the console fetches and installs, one per line.
// Sends links; returns the refused ones and why.
async function sendLinks(text) {
  const r = await fetch(api + "install", { method: "POST", cache: "no-store", headers: { "Content-Type": "text/plain" }, body: text });
  const t = await r.text(),
    links = parsed(t).links;
  if (!Array.isArray(links)) throw failure(t, r.status);
  if (links.some((l) => l.queued)) {
    busy = true;
    poll();
  }
  const refused = links.filter((l) => !l.queued),
    first = refused[0];
  return { left: refused.map((l) => l.link).join("\n"), why: first ? first.link + ": " + onward(fault(first, first.error).message) : "" };
}
// The field grows with its lines, up to four.
const fitLinks = (box) => (box.rows = Math.min(4, Math.max(1, box.value.split("\n").length)));
$("linkForm").onsubmit = guard(async (e) => {
  e.preventDefault();
  const box = $("linkText");
  if (!box.value.trim()) return box.focus();
  const sent = await sendLinks(box.value);
  box.value = sent.left;
  fitLinks(box);
  if (sent.why) notice(sent.why);
});
$("linkText").oninput = (e) => fitLinks(e.target);
// Enter sends; Shift+Enter starts another line.
$("linkText").onkeydown = (e) => {
  if (keyNames[e.key] !== "↵" || e.shiftKey || e.isComposing) return;
  e.preventDefault();
  $("linkForm").requestSubmit();
};
// Phones have no sidebar: the same field in a dialog.
function askLinks() {
  const label = document.createElement("label"),
    words = document.createElement("span"),
    box = document.createElement("textarea");
  Object.assign(box, { rows: 3, spellcheck: false, autocomplete: "off", autocapitalize: "off" });
  words.textContent = T.web_link_lines;
  label.className = "fld";
  label.append(words, box);
  const go = guard(async () => {
    if (!box.value.trim()) return box.focus();
    const sent = await sendLinks(box.value);
    if (!sent.why) return closeDialog();
    box.value = sent.left;
    $("dlgText").textContent = sent.why;
    $("dlgText").hidden = false;
  });
  showDialog(T.web_remote_install, "", [button(T.button_install, go, "p")], null, [label]);
  box.focus();
}
