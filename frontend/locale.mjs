import en from "./locales/en.json" with { type: "json" };
let current = "ru";
export function language(choice, system = globalThis.navigator?.language) {
  current = (choice === "auto" ? !/^ru\b/i.test(system || "ru") : choice === "en") ? "en" : "ru";
  return current;
}
export function tr(value) {
  if (current !== "en" || typeof value !== "string") return value;
  const key = value.trim().replace(/\s+/g," ");
  return Object.hasOwn(en,key) ? value.replace(value.trim(),en[key]) : value;
}
export function localFields(schema, lang) {
  return Object.fromEntries(schema.map(f=>[f.key,lang === "ru" ? f : {
    ...f,label:tr(f.label),hint:tr(f.label) + " · " + f.key,
  }]));
}
