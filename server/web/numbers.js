// The marks numbers are written with; the console names them.
let marks = { decimal: ".", group: "," };
// Takes the console's marks and tells whether they differ.
const useMarks = (next) => {
  const differs = !!next && (next.decimal !== marks.decimal || next.group !== marks.group);
  if (differs) marks = next;
  return differs;
};
// `value` with `places` decimals, its whole part grouped by thousands.
const number = (value, places) => {
  const [whole, decimals] = Math.abs(value).toFixed(places).split(".");
  const grouped = whole.replace(/\B(?=(\d{3})+$)/g, marks.group);
  return (value < 0 ? "-" : "") + grouped + (decimals === undefined ? "" : marks.decimal + decimals);
};
// A whole count, its thousands set apart.
const count = (n) => number(Math.round(n), 0);
