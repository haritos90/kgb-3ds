// The setting's word as last read, sent or kept here.
let webTheme = document.documentElement.dataset.theme || C.browser_theme,
  themeSending = false;
function takeTheme(word) {
  webTheme = word;
  keepTheme(word);
  $("webTheme").value = word;
}
$("webTheme").value = webTheme;
$("webTheme").onchange = guard(async () => {
  const word = $("webTheme").value;
  themeSending = true;
  try {
    await request(api + "web_theme?value=" + encodeURIComponent(word), { method: "POST" });
    takeTheme(word);
  } catch (e) {
    $("webTheme").value = webTheme;
    throw e;
  } finally {
    themeSending = false;
  }
});
async function consoleAction(endpoint, text) {
  const r = await fetch(api + endpoint, { method: "POST" });
  if (r.status !== 202) throw failure(await r.text(), r.status);
  // Under a closed lid the console serves on until it opens.
  if ((await r.json()).waits === "lid") return void notice(T.web_launch_waits, true);
  stopped = true;
  clearTimeout(pollTimer);
  notice(text, true);
}
function restarting() {
  if (stopped) return;
  stopped = true;
  clearTimeout(pollTimer);
  notice(T.update_title + " · " + T.update_restarting, true);
  const since = Date.now();
  const wait = async () => {
    const answered = await rawFetch(api + "info", { cache: "no-store" }).then(() => true, () => false);
    if (answered && Date.now() - since > 4000) return location.reload();
    setTimeout(wait, 1000);
  };
  setTimeout(wait, 2500);
}
const reboot = () => confirmAction(T.prompt_reboot, T.prompt_launch_closes, T.button_reboot, () => consoleAction("reboot", T.web_rebooting), true);
const powerOff = () =>
  confirmAction(T.prompt_power_off, T.prompt_launch_closes, T.button_power_off, () => consoleAction("poweroff", T.web_powering_off), true);
const signOut = guard(async () => {
  await request(api + "session/end", { method: "POST" });
  location.reload();
});
async function copyText(value) {
  if (navigator.clipboard && window.isSecureContext) await navigator.clipboard.writeText(value);
  else {
    const input = document.createElement("textarea");
    input.value = value;
    $("dlgBody").append(input);
    input.select();
    const copied = document.execCommand("copy");
    input.remove();
    if (!copied) throw Error(T.web_copy_failed);
  }
  notice(T.web_checksum_copied, true);
}
async function checksum(item) {
  const p = join(S.folder, item.name);
  if (hashes.has(p)) return;
  hashes.add(p);
  try {
    const result = await request(api + "hash?path=" + encodeURIComponent(p));
    const body = [["crc32", "CRC32"], ["sha256", "SHA-256"]].flatMap(([key, name]) => {
      const head = document.createElement("div"),
        code = document.createElement("code");
      head.className = "kh";
      head.append(name, button(T.action_copy, guard(() => copyText(result[key]))));
      code.className = "hash mono";
      code.textContent = result[key];
      return [head, code];
    });
    showDialog(T.kind_checksum + " · " + item.name, "", [], null, body);
  } finally {
    hashes.delete(p);
  }
}
function askNandPin(refused = "") {
  const open = button(
    T.control_open,
    guard(async () => {
      const pin = $("dlgInput").value;
      closeDialog();
      const r = await fetch(api + "session", {
        method: "POST",
        cache: "no-store",
        headers: { "Content-Type": C.form_type },
        body: C.nand_field + "=" + encodeURIComponent(pin),
      });
      if (!r.ok) {
        const e = failure(await r.text(), r.status);
        if (asksNandPin(e)) return askNandPin(e.failure === F.pin_expired ? T.web_pin_expired : T.web_pin_wrong);
        throw e;
      }
      await list();
    }),
    "p",
  );
  showDialog(T.web_nand_pin, refused, [open], { label: T.setting_pin, pin: true });
}
