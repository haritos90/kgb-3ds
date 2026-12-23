// The lists' orders and filters, kept in this browser.
const viewsKey = "views";
// A kept order, while its key is still one of these.
const keptSort = (kept, keys, first) => (Array.isArray(kept) && keys.includes(kept[0]) && Math.abs(kept[1]) === 1 ? kept : first);
const keptOne = (kept, values, first) => (values.includes(kept) ? kept : first);
const keptViews = (key) => {
  const kept = stored(() => JSON.parse(localStorage.getItem(key)));
  return kept && typeof kept === "object" ? kept : {};
};
const keepIn = (key, views) => stored(() => localStorage.setItem(key, JSON.stringify(views)));
function takeViews() {
  const { sort, kind, hide } = keptViews(viewsKey);
  S.sort.files = keptSort(sort?.files, ["name", "size", "mtime"], S.sort.files);
  S.sort.titles = keptSort(sort?.titles, ["name", "version", "size", "media", "region", "product", "id"], S.sort.titles);
  S.kind = keptOne(kind, titleKinds.map(([key]) => key), "");
  S.hide = new Set(Object.keys(typeNames).filter((type) => Array.isArray(hide) && hide.includes(type)));
  for (const type of S.hide) $("logLines").classList.add("hide-" + type);
}
const keepViews = () => keepIn(viewsKey, { sort: { files: S.sort.files, titles: S.sort.titles }, kind: S.kind, hide: [...S.hide] });
