// Phones show the theme with System; wide screens at the sidebar's foot.
function place() {
  (narrow.matches ? $("slot") : $("side")).append($("themeBox"));
  show(S.v);
}
narrow.addEventListener("change", place);
fetch(api + "types")
  .then((r) => r.json())
  .then((found) => {
    types = found;
    $("installHint").textContent = types.hint;
    $("installInput").accept = types.install;
    if (S.v === "files") renderList();
  });
readLocation();
takeViews();
place();
list();
poll();
if (S.folder !== "/") request(api + "ls?path=%2F").then((data) => takeRoots(data.entries) && renderSide(), () => {});
