// The setting's theme at the last visit, else the browser's.
const themeKey = "web_theme";
// Storage's answer, or null where the browser refuses it.
const stored = (read) => {
  try {
    return read();
  } catch {
    return null;
  }
};
function showTheme(word) {
  const root = document.documentElement;
  if (word && word !== C.browser_theme) root.dataset.theme = word;
  else delete root.dataset.theme;
}
// Shows the setting's theme and keeps it for next time.
function keepTheme(word) {
  showTheme(word);
  stored(() => localStorage.setItem(themeKey, word));
}
showTheme(stored(() => localStorage.getItem(themeKey)));
addEventListener("storage", (e) => e.key === themeKey && showTheme(e.newValue));
