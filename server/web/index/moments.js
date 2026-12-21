// The console's patterns; the first info replaces these.
let shape = { date: "MM/DD/YYYY", time: "HH:MM" };
// Takes the console's patterns and tells whether they differ.
const useShape = ({ date, time }) => {
  const differs = date !== shape.date || time !== shape.time;
  if (differs) shape = { date, time };
  return differs;
};
const two = (n) => String(n).padStart(2, "0");
const months = [T.month_jan, T.month_feb, T.month_mar, T.month_apr, T.month_may, T.month_jun, T.month_jul, T.month_aug, T.month_sep, T.month_oct, T.month_nov, T.month_dec];
// No zone: a stored time reads as its fields.
const dateText = (d) => {
  const parts = { YYYY: d.getUTCFullYear(), MMM: months[d.getUTCMonth()], MM: two(d.getUTCMonth() + 1), DD: two(d.getUTCDate()) };
  return shape.date.replace(/YYYY|MMM|MM|DD/g, (part) => parts[part]);
};
const clockText = (d) => {
  const hours = d.getUTCHours(),
    parts = { HH: two(hours), h: ((hours + 11) % 12) + 1, MM: two(d.getUTCMinutes()), SS: two(d.getUTCSeconds()) },
    text = shape.time.replace(/ AM$/, "").replace(/HH|h|MM|SS/g, (part) => parts[part]);
  return shape.time.endsWith("AM") ? fill(hours < 12 ? T.time_am : T.time_pm, text) : text;
};
// `joint` is the console's date and time text.
const stamp = (seconds, joint) => {
  if (!seconds) return "";
  const d = new Date(seconds * 1000);
  return fill(joint, dateText(d), clockText(d));
};
