// node compare.mjs PAGE.html ANSWER: the WebAssembly inside a built page and
// the native build (cargo build --example answer) reply to the same requests
// with the same bytes. tests/browser_bot.rs checks that build with the program.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

const [page, native] = process.argv.slice(2);
const wasm = Buffer.from(readFileSync(page, "utf8").match(/const WASM = "([^"]+)"/)[1], "base64");
const { exports: core } = (await WebAssembly.instantiate(wasm, {})).instance;
const ask = (text) => {
  const raw = new TextEncoder().encode(text);
  const at = core.bc_bot_input(raw.length);
  if (!at) return "null";
  new Uint8Array(core.memory.buffer, at, raw.length).set(raw);
  const out = core.bc_bot_run();
  return new TextDecoder().decode(new Uint8Array(core.memory.buffer, out, core.bc_bot_len()));
};

let seed = 20261223;
const roll = (n) => ((seed = (Math.imul(seed, 1103515245) + 12345) >>> 0) >>> 12) % n;
const pick = (list) => list[roll(list.length)];
const requests = ['{"schema":"other"}', "not json", '{"schema":"bc.bot.web/1","name":"x","rule":[],"reports":[]}'];
for (let i = 0; i < 7000; i++) {
  const point = pick(["", "", "", ".5", ".25", ".0", ".0845"]), target = roll(17) ? `${roll(9) - 4}${point}` : pick(["1200", "1.200", "4.30", "-1.500", "30", "86", "12 345", "12-345", "4 1/2"]), near = (n) => `${parseInt(target, 10) + n}`;
  const word = pick(["at-least", "exactly", "more-than", "at-most", "less-than", "about", "between", "between"]), high = near(roll(5)) + pick(["", point]);
  const number = word !== "between" ? [target] : pick([[target, "and", high], [target, high], [`${target}-${high}`], ...(roll(5) ? [] : [[target, "-", high], [target, `-${high}`]]), [target]]);
  const other = roll(6) ? [] : [...pick([[], ["and"], ["or"]]), pick(["at-most", "less-than", "at-least"]), high];
  const rule = [pick(["Town Office", "Office"]), "Day", roll(12) ? "thing" : "finish-time", word, ...number, ...other, ...pick([[], ["units"], ["tenths-of-a-unit"], ["Hundredths"], ...(roll(7) ? [] : [["hours"], ["minutes"], ["days"], ["pounds"], ["feet"], ["C"], ["degrees-F"], ["1-2-cups"], ["345.6-dollars"], ["c"], ["million-dollars"], ["km"], ["kg"], ["mph"], ["thousand-units"]])])];
  const reports = Array.from({ length: roll(7) }, () => [
    pick([rule[0], rule[0], rule[0].toLowerCase(), "Blog"]),
    pick([near(roll(5) - 2), near(roll(5) - 2) + ".0", near(roll(3) - 1) + ".5", near(0) + ".08449", target, target, "-.25", ...(roll(6) ? [] : ["1.350", "3.58", "4.30", "3.50", "270", "14301", "2.11", "3.8", "72", "84", "31", "-5.2"]), ...(roll(26) ? [] : ["1,204.5", "4.555555555555", "$4", "1.234,5", "0,125", "3:58:21", "3:58", "4:30", "4-2", "3 - 1", "minus 4", "5 of 7", "12 345", "12-345", "110-105", "1 234,5", "4 1/2", "1/2", "4h45m", "4 hours 45 minutes", "5'6", "2 days 3 hours", "3 for 1 against", "3 no 1 yes", "88F", "31°C", "13cm", "3.1mi", "22lb", "35kt", "$98.4M", "5k", "1.2 billion", "T", "trace"])]),
    ...pick([[], [], [], [], ["--draft"], ["other"], ["units"], ...(roll(12) ? [] : [["minutes"], ["hrs"], ["of", "7"], ["hours", "45", "minutes"], ["for", "3", "against"], ["no", "3", "yes"], ["for"], ["million"], ["million-units"], ["cm"], ["miles"], ["pounds"], ["km/h"], ["units", "of", "snow"], ["days"], ["1"], ["F"], ["C"]]), ["--replaces", `${rule[0].replace(" ", "-")}-${1 + roll(3)}`]]),
  ]);
  requests.push(JSON.stringify({ schema: "bc.bot.web/1", name: "my-bot", rule, reports }));
}
const said = execFileSync(native, { input: requests.join("\n") + "\n", maxBuffer: 1 << 28 }).toString().trimEnd().split("\n");
// The page's own script, for what it keeps between one report and the next.
const html = readFileSync(page, "utf8");
const piece = (from, to) => { const at = html.indexOf(from); return html.slice(at, html.indexOf(to, at)); };
const parts = [["const NAME = ", "let core"], ["const told = ", "const say = "], ["const typed = ", "// A button that"], ["const HINTS = ", '$("back").onsubmit']];
const { asked, already, kept, apart, read, pasted, taken, reportOf, ruleOf, plainly } = new Function("core", "MOST", parts.map((p) => piece(...p)).join("\n") + "return { asked: ask, already, kept, apart, read, pasted, taken, reportOf, ruleOf, plainly };")(core, 200);
// The same rule and reports worked out here, in numbers a person would read.
// Bots typed as 45 tenths read a report of 43 as 4.3, and no other bot does.
const counts = { "at-least": (n, t) => n >= t, "more-than": (n, t) => n > t, exactly: (n, t) => n === t, "at-most": (n, t) => n <= t, "less-than": (n, t) => n < t, between: (n, t) => n >= t };
const met = ({ comparison, target, to }, n) => { const [low, high = "at-most"] = comparison.split(" "); return counts[low](n, Number(target)) && (!to || counts[high](n, Number(to))); };
let answered = 0, checked = 0, decimals = 0, switched = 0;
requests.forEach((q, i) => {
  const here = ask(q), wrong = (what) => { throw new Error(`${what} ${q}\npage    ${here}\nprogram ${said[i]}`); };
  if (here !== said[i]) wrong("Different replies to");
  const { ok, result } = JSON.parse(here);
  if (!ok) return;
  answered++;
  const { rule: typed, reports } = JSON.parse(q);
  const rule = result.plain || result.rule, parts = { tenths: 10, hundredths: 100 }[typed.at(-1).split("-")[0].toLowerCase()] || 1, by = {};
  result.steps.forEach((step, n) => {
    const [, value, unit] = reports[n], read = Number(value.replace(",", "")) / (value.includes(".") || /^\w/.test(unit || "") ? 1 : parts);
    if (Number((step.plain || step).value) !== read) wrong(`Report ${value} was read as ${(step.plain || step).value} in`);
    by[step.id] = read;
    if (!/YES|NO/.test(step.verdict)) return;
    checked++; decimals += /\./.test(rule.target + rule.to + step.used.map((id) => by[id]).join());
    if (step.used.some((id) => (step.verdict === "YES") !== met(rule, by[id]))) wrong("Wrong answer to");
  });
  // A bot typed in tenths says how it reads a number, and what it is without them.
  if ((parts > 1) !== Boolean(result.plain && result.note)) wrong("No word on how it reads a number in");
  if (/tenths|hundredths|1e-/i.test(JSON.stringify([result.question, rule, result.note, result.steps.filter((s) => !/Set aside.*unit/.test(s.message))]))) wrong("Words nobody should read in the reply to");
  // The page keeps what it was told and hands it back with the next report.
  // The program has every line as it was typed. Both read each one the same.
  let bot = taken(asked(ruleOf({ result }), []), []);
  reports.forEach(([who, value, ...more], n) => {
    const at = more.indexOf("--replaces"), given = { who, value, draft: more.includes("--draft"), ...(at < 0 ? {} : { replaces: more[at + 1] }), ...(/^\w/.test(more[0] || "") ? { unit: more.join("-") } : {}) };
    const reply = asked(bot.rule, [...bot.reports, given]), last = reply.ok && reply.result.steps.at(-1);
    if (JSON.stringify(last) !== JSON.stringify(result.steps[n])) wrong(`Kept a report at a time, report ${n + 1} is ${JSON.stringify(last || reply.message)} in`);
    if (!last.repeat) bot.reports.push(reportOf(last, given));
  });
  // Changed to plain numbers, it gives the same answers.
  const answers = (b) => JSON.stringify(asked(b.rule, b.reports).result.steps.map((s) => [s.id, s.verdict, s.used, s.excluded, (s.plain || s).value]));
  const without = plainly(bot);
  if (parts > 1) switched++;
  if (answers(without) !== answers(bot) || asked(without.rule, []).result.plain) wrong(`${JSON.stringify(without)} in plain numbers doesn't match`);
});
if (said.length !== requests.length || answered < 1500 || checked < 1800 || decimals < 1200 || switched < 300) throw new Error(`Too few answers to compare: ${answered}, ${checked}, ${decimals} and ${switched}`);

// A person pastes what they typed with everything the program printed. The
// page keeps only their own lines, whatever the program's words are today.
const typed = ["new my-bot Office Day thing at-least 5 units", "tell my-bot Office 6 units", "tell my-bot Office 4 units"].map((l) => l.split(" "));
const one = (rule, reports, fresh) => {
  const [reply] = execFileSync(native, { input: JSON.stringify({ schema: "bc.bot.web/1", name: "my-bot", rule, reports, new: fresh }) + "\n" }).toString().split("\n");
  return JSON.parse(reply);
};
const screens = ["", ...one(typed[0].slice(2), typed.slice(1).map((l) => l.slice(2))).result.steps.map((s) => s.message)];
const wrong = one(typed[0].slice(2, 5), []).message;
if (!screens[2].includes("--replaces Office-1") || !wrong.includes("--bot new")) throw new Error("The program no longer prints the lines this check is about");
const paste = [wrong, ...typed.map((l, i) => `./botcore --bot ${l.join(" ")}\n${screens[i]}`)].join("\n");
for (const text of [paste, paste.replaceAll("\n", "\n> "), paste.replaceAll("\n./", "\n```bash\n./")]) {
  const { lines } = kept(text);
  if (JSON.stringify(lines) !== JSON.stringify(typed)) throw new Error(`The page took a line nobody typed\n${lines.map((l) => l.join(" ")).join("\n")}`);
}

// Which bot each pasted report counts in: "name: numbers", or why none of
// these lines are taken. A report never moves to another bot.
const B = "./botcore --bot ", snow = `${B}new my-bot Office Day snow at-least 5`, rain = `${B}new my-bot Office Day rain at-least 1`, tell = (name, n) => `${B}tell ${name} Office ${n}`;
const same = [snow, tell("my-bot", 6)].join("\n");
const other = (text, name) => text.replaceAll("my-bot", name);
const readme = JSON.parse(html.match(/const README = (\[.*\]);/)[1]).map((l) => B + l);
const crowd = `${B}new my-bot Office Day viewers at-least 9 million-viewers`;
const asks = one("Office Day viewers at-least 9 million-viewers".split(" "), [["Office", "8400000"]], 0).message;
if (!asks.startsWith("Nothing was recorded. ")) throw new Error("The program no longer asks first the way the page looks for");
// As a chat shows commands to type, or as they look in a terminal.
const shell = (lines) => "```bash\n" + lines.replace(/^/gm, "$ ") + "\n```";
const help = readFileSync(new URL("../src/guides/quick.rs", import.meta.url), "utf8").match(/HELP: &str =\s*"([\s\S]*?)";/)[1];
const cases = [
  ["one bot", same, "my-bot: 6"],
  ["a screen with a report it asked about", [crowd, tell("my-bot", 8400000), asks, tell("my-bot", 8.4)].join("\n"), "my-bot: 8.4"],
  ["a screen that ends with one it asked about", [crowd, tell("my-bot", 8.4), tell("my-bot", 8400000), asks].join("\n").replaceAll("\n", "\n> "), "my-bot: 8.4"],
  ["the number it asked about, sent as it says", [crowd, tell("my-bot", 8400000), asks, tell("my-bot", "8400000 million-viewers")].join("\n"), "my-bot: 8400000"],
  ["an older line it would ask about now", [crowd, tell("my-bot", 8400000)].join("\n"), "my-bot: 8400000"],
  ["two bots with an older line it would ask about now", [crowd, tell("my-bot", 8400000), other(crowd, "b-bot"), tell("b-bot", 8400000)].join("\n"), "my-bot: 8400000, b-bot: 8400000"],
  ["two bots, line by line", [snow, rain.replace("my-bot", "rain-bot"), tell("rain-bot", 2), tell("my-bot", 6)].join("\n"), "my-bot: 6, rain-bot: 2"],
  ["one name, two rules", [same, rain, tell("my-bot", 2)].join("\n"), /^Two rules use the name my-bot\. One is “Office Day snow at-least 5”\. The other is “Office Day rain at-least 1”\. Nothing was changed\. /],
  ["one name, two rules, no reports", [snow, rain].join("\n"), /^Two rules use the name /],
  ["the same rule twice", [same, snow.replace("Office", "office"), tell("my-bot", 4)].join("\n"), "my-bot: 6 4"],
  ["a mistake, then the line again", [snow.replace(" 5", " 5k"), snow, tell("my-bot", 6)].join("\n"), "my-bot: 6"],
  ["reports after a mistake", [snow.replace(" 5", " 5k"), tell("my-bot", 6), snow].join("\n"), /^Nothing was recorded\.\nWrite 5000 instead of 5k/],
  ["another rule with a mistake", [same, rain.replace(" 1", " 1m"), tell("my-bot", 2)].join("\n"), /^Line 3\. .*1m/s],
  ["decimals", [snow.replace(" 5", " 5.5 inches"), tell("my-bot", 6), tell("my-bot", "5.50"), tell("my-bot", "0.6 inches")].join("\n"), "my-bot: 6 5.5 0.6"],
  ["an old line in tenths", [snow.replace(" 5", " 55 tenths-of-an-inch"), tell("my-bot", 60), tell("my-bot", 6), tell("my-bot", "6.0 --draft")].join("\n"), "my-bot: 6 0.6 6"],
  ["a range with a dash on its own", [snow.replace("at-least 5", "between 4 - 5"), tell("my-bot", 6)].join("\n"), "my-bot: 6"],
  ["the lead's case", [snow.replace(" 5", " 45 tenths-of-an-inch"), tell("my-bot", 43)].join("\n"), "my-bot: 4.3"],
  ["an old line, then a new one", [snow.replace(" 5", " 55 tenths-of-an-inch"), tell("my-bot", 43), snow.replace(" 5", " 5.5 inches"), tell("my-bot", 6)].join("\n"), "my-bot: 4.3 0.6"],
  ["a new line, then an old one", [snow.replace(" 5", " 5.5 inches"), tell("my-bot", 6), snow.replace(" 5", " 55 tenths-of-an-inch"), tell("my-bot", 43)].join("\n"), /^Two rules use the name my-bot\. One is “Office Day snow at-least 5\.5 inches”\. The other is “Office Day snow at-least 55 tenths-of-an-inch”\./],
  ["a rule with a space in its number", [snow.replace(" 5", " 12 345 visitors"), tell("my-bot", 6)].join("\n"), /^Nothing was recorded\..*Write 12345 instead\s+of 12 345\./s],
  ["a report with a space in its number", [same, tell("my-bot", "12 345")].join("\n"), /^Line 3\. Nothing was recorded\..*Write 12345 instead\s+of 12 345\./s],
  ["a report with no bot", [same, tell("rain-bot", 2)].join("\n"), /^There’s no bot called|^The page couldn’t find a rule/],
  ["a line for a paid pack", "./botcore --pack open weather-highs", /^The free browser page can’t open packs\.\nDownload Bot Core for free /],
  ["a line for a paid pack, and a bot's", `./botcore --pack open weather-highs\n${same}`, "my-bot: 6"],
  ["a chat's sample", `A bot line looks like this:\n${rain.replace("my-bot", "rain-bot")}\n\nHere is yours.\n${same}`, "rain-bot:, my-bot: 6, maybe a sample rain-bot"],
  ["a sample with your bot's name", `A bot line looks like this:\n${rain}\n\nHere is yours.\n${same}`, "my-bot: 6, left out my-bot"],
  ["a sample with your bot's name, last", `${same}\n\nA rain bot looks like this:\n${rain}`, "my-bot: 6, left out my-bot"],
  ["a sample with your bot's name and a report", `${same}\nIt looks like this:\n${rain}\n${tell("my-bot", 2)}`, /^Two rules use the name /],
  ["your own line, shown as a sample first", `It looks like this:\n${snow}\n${same}`, "my-bot: 6"],
  ["a report in other capitals", [snow, tell("My-Bot", 6)].join("\n"), "my-bot: 6"],
  ["one name in two capitals", [same, rain.replace("my-bot", "My-Bot")].join("\n"), /^Two rules use the name /],
  ["a sample with reports is somebody's bot", `It looks like this:\n${rain.replace("my-bot", "rain-bot")}\n${tell("rain-bot", 2)}\n${same}`, "rain-bot: 2, my-bot: 6, maybe a sample rain-bot"],
  ["a sample alone", `Your bot looks like this:\n${snow}`, "my-bot:"],
  ["a sample of your own bot with a made-up report", `A bot looks like this:\n${same}\n\nHere is yours.\n${snow}\n${tell("my-bot", 4)}`, "my-bot: 4, not counted my-bot Office 6"],
  ["your bot, then a sample of it with a made-up report", `${snow}\n${tell("my-bot", 4)}\n\nFor example:\n${same}`, "my-bot: 4, not counted my-bot Office 6"],
  ["a sample of a range written another way", `A bot looks like this:\n${snow.replace("at-least 5", "between 4 and 5")}\n${tell("my-bot", 6)}\nYours:\n${snow.replace("at-least 5", "between 4 5")}\n${tell("my-bot", 4)}`, "my-bot: 4, left out my-bot, not counted my-bot Office 6"],
  ["a sample report", `${snow}\nTell it each report like this:\n${tell("my-bot", 6)}`, "my-bot:, not counted my-bot Office 6"],
  ["a sample with the report you gave", `A bot looks like this:\n${same}\n\nHere is yours.\n${same}`, "my-bot: 6"],
  ["the README's example in a chat's answer", `Bot Core's README shows this:\n${readme.slice(0, 3).join("\n")}\n\nHere is yours.\n${same}`, "my-bot: 6, left out the README's example"],
  ["a README report on its own in a chat's answer", `Here is your bot.\n${same}\nThe README has this one.\n${readme[2]}`, "my-bot: 6, left out the README's example"],
  ["the README's example with a report of your own", `I tried these.\n${readme.slice(0, 3).join("\n")}\n${B}tell example-bot Maple-Hollow-Office 3`, "example-bot: 3, left out the README's example"],
  ["the README's example by itself", `This is the example.\n${readme.slice(0, 6).join("\n")}`, "example-bot: 8 6 4 4 7"],
  ["your copy of two bots, with the README's example", [...readme.slice(0, 6), same].join("\n"), "example-bot: 8 6 4 4 7, my-bot: 6"],
  ["the README's two places in a chat's answer", `The README shows this:\n${readme.slice(6).join("\n")}\n\nHere is yours.\n${same}`, "my-bot: 6, left out the README's example"],
  // A chat often shows its sample in a block with prompts and yours without.
  ["a sample after prompts, and your own bot", `It works like this:\n${shell(`${rain}\n${tell("my-bot", 2)}`).replaceAll("my-bot", "your-bot")}\nMine:\n${same}`, "your-bot: 2, my-bot: 6, maybe a sample your-bot"],
  ["a sample after prompts with your bot's name", `It works like this:\n${shell(`${snow}\n${tell("my-bot", 5)}`)}\nMine:\n${snow}\n${tell("my-bot", 3)}`, "my-bot: 3, not counted my-bot Office 5"],
  ["a sample after prompts with no report", `It works like this:\n${shell(rain).replaceAll("my-bot", "your-bot")}\nMine:\n${same}`, "your-bot:, my-bot: 6, maybe a sample your-bot"],
  ["a sample after prompts with another rule", `It works like this:\n${shell(rain)}\nMine:\n${same}`, "my-bot: 6, left out my-bot"],
  ["a sample under a laptop's prompt", `A bot looks like this:\nme@laptop ~ % ${snow}\nme@laptop ~ % ${tell("my-bot", 5)}\nMine:\n${snow}\n${tell("my-bot", 3)}`, "my-bot: 3, not counted my-bot Office 5"],
  ["a sample under a Windows prompt", `A bot looks like this:\nPS C:\\Users\\me> ${snow}\nPS C:\\Users\\me> ${tell("my-bot", 5)}\nMine:\n${snow}\n${tell("my-bot", 3)}`, "my-bot: 3, not counted my-bot Office 5"],
  ["a numbered sample in bold words", `**A bot looks like this:**\n1. ${snow}\n2. ${tell("my-bot", 5)}\n\n**Yours:**\n1. ${snow}\n2. ${tell("my-bot", 3)}`, "my-bot: 3, not counted my-bot Office 5"],
  ["a sample under a pointing hand", `A bot looks like this 👇\n- ${snow}\n- ${tell("my-bot", 5)}\nYours 👇\n- ${snow}\n- ${tell("my-bot", 3)}`, "my-bot: 3, not counted my-bot Office 5"],
  ["a report after something like", `${snow}\nThen send something like:\n${tell("my-bot", 6)}`, "my-bot:, not counted my-bot Office 6"],
  ["a copied terminal, then your copy of two bots", `${shell(`${snow}\n${tell("my-bot", 6)}`)}\nAnd from the page:\n${[rain.replace("my-bot", "rain-bot"), tell("rain-bot", 2), snow, tell("my-bot", 6), tell("my-bot", 4)].join("\n")}`, "my-bot: 6 4, rain-bot: 2"],
  ["lines quoted in part", `> ${snow}\n> ${tell("my-bot", 6)}\nand\n${rain.replace("my-bot", "rain-bot")}\n${tell("rain-bot", 2)}`, "my-bot: 6, rain-bot: 2"],
  ["the program's help in a copied terminal", `$ ./botcore --help\n${help}\n${shell(same)}`, "my-bot: 6, left out the README's example"],
];
for (const [what, text, want] of cases) {
  const { all: bots, left, samples, shown, example } = pasted(text, []), wrong = bots.find((b) => b.wrong);
  const got = wrong ? wrong.wrong : [...bots.map((b) => `${b.name}: ${(b.reports.length ? asked(b.rule, b.reports).result.steps : []).map((s) => (s.plain || s).value).join(" ")}`.trim()), ...left.map((n) => `left out ${n}`), ...(bots.length > 1 ? samples : []).map((n) => `maybe a sample ${n}`), ...shown.map((w) => `not counted ${w.slice(1).join(" ")}`), ...(example ? ["left out the README's example"] : [])].join(", ");
  if (want instanceof RegExp ? !want.test(got) : got !== want) throw new Error(`Pasting ${what} gave\n${got}\ninstead of ${want}`);
}
// Which bot that was here each pasted one is: "pasted is here". Two pasted ones
// are never the same one, whatever their rules.
const matches = [
  ["two bots with one rule", [], [snow, other(same, "b-bot")], ""],
  ["a sample with your bot's rule", [], [other(snow, "your-bot"), same], ""],
  ["a sample, and your newer bot", [snow], [other(snow, "your-bot"), same], "my-bot is my-bot"],
  ["your bot under another name", [other(same, "day-bot")], [snow], "my-bot is day-bot"],
  ["two bots, and one of them here", [other(snow, "day-bot")], [same, other(same, "b-bot")], "my-bot is day-bot"],
  ["two bots with one rule, both here", [snow, other(same, "b-bot")], [other(same, "b-bot"), same], "b-bot is b-bot, my-bot is my-bot"],
  ["other reports", [same], [[snow, tell("my-bot", 4)].join("\n")], ""],
  ["1.2 where the bot here was typed 1.200", [snow.replace(" 5", " 1.200 miles")], [`${snow.replace(" 5", " 1.2 miles")}\n${tell("my-bot", 2)}`], "my-bot is my-bot"],
  ["1.200 where the bot here was typed 1.2", [`${snow.replace(" 5", " 1.2 miles")}\n${tell("my-bot", "1.350")}`], [`${snow.replace(" 5", " 1.200 miles")}\n${tell("my-bot", "1.35")}`], "my-bot is my-bot"],
  ["the line the way the bot shows it", [snow.replace(" 5", " 45 tenths-of-an-inch")], [snow.replace(" 5", " 4.5 inches")], "my-bot is my-bot"],
  ["the same report either way", [`${snow.replace(" 5", " 45 tenths-of-an-inch")}\n${tell("my-bot", 60)}`], [`${snow.replace(" 5", " 4.5 inches")}\n${tell("my-bot", 6)}`], "my-bot is my-bot"],
  ["6 inches, and a 6 that was read as 0.6", [`${snow.replace(" 5", " 45 tenths-of-an-inch")}\n${tell("my-bot", 6)}`], [`${snow.replace(" 5", " 4.5 inches")}\n${tell("my-bot", 6)}`], ""],
];
for (const [what, here, again, want] of matches) {
  const bots = (texts) => texts.map((text) => read(apart(kept(text).lines)[0]));
  const got = [...already(bots(again), bots(here))].map(([it, b]) => `${it.name} is ${b.name}`).join(", ");
  if (got !== want) throw new Error(`Pasting ${what} gave "${got}" instead of "${want}"`);
}
// Reports pasted by themselves, for bots that are here: "name: numbers" after
// it, or why none are taken. They're new, so it asks what it asks when typed.
const dayTwo = [
  ["a score", [snow], tell("my-bot", 6), "my-bot: 6"],
  ["scores for two bots, in a chat's answer", [snow, other(same, "b-bot")], `Here you go!\n${tell("my-bot", 4)}\n${tell("b-bot", 7)}`, "my-bot: 4, b-bot: 6 7"],
  ["a score in other capitals", [snow], tell("My-Bot", 6), "my-bot: 6"],
  ["the same score again", [same], tell("my-bot", 6), "my-bot: 6"],
  ["an early score, then the final one", [snow], [tell("my-bot", "4 --draft"), tell("my-bot", 6)].join("\n"), "my-bot: 4 6"],
  ["a score that corrects one", [same], tell("my-bot", "4 --replaces Office-1"), "my-bot: 6 4"],
  ["a bot in tenths", [snow.replace(" 5", " 45 tenths-of-an-inch")], tell("my-bot", "6.0"), "my-bot: 6"],
  ["a bot that isn't here", [snow], tell("rain-bot", 2), /^There’s no bot called rain-bot here\. Nothing was changed\. /],
  ["one that's here and one that isn't", [snow], [tell("my-bot", 6), tell("rain-bot", 2)].join("\n"), /^There’s no bot called rain-bot here\. Nothing was changed\. /],
  ["one with a new report, and a whole new one that has its rule", [same], [other(same, "a-bot"), tell("my-bot", 4)].join("\n"), "a-bot: 6, my-bot: 6 4"],
  ["one that's here and a whole new one", [snow], [tell("my-bot", 6), other(same, "b-bot")].join("\n"), "my-bot: 6, b-bot: 6"],
  ["a number it asks about", [crowd], tell("my-bot", 8400000), /^Line 1\. Nothing was recorded\. /],
  ["a number it asks about, after one that's fine", [[crowd, tell("my-bot", 9.1)].join("\n")], [tell("my-bot", 9.4), tell("my-bot", 8400000)].join("\n"), /^Line 2\. Nothing was recorded\. /],
  ["a plain 6 for a bot in tenths", [snow.replace(" 5", " 45 tenths-of-an-inch")], tell("my-bot", 6), /^Line 1\. Nothing was recorded\. .*send 6\.0/s],
  ["a number that went back to an earlier one", [[same, tell("my-bot", "4 --replaces Office-1")].join("\n")], tell("my-bot", 6), /^Line 1\. “tell my-bot Office 6” repeats Office-1, which Office-2 replaced\. Nothing you pasted was recorded\. (?!.*ignore)/],
  ["that number, and another bot's new one", [[same, tell("my-bot", "4 --replaces Office-1")].join("\n"), other(snow, "b-bot")], [tell("b-bot", 7), tell("my-bot", 6)].join("\n"), /^Line 1\. “tell my-bot Office 6” repeats Office-1, .* Nothing you pasted was recorded\. .* remove that line and paste the rest again/],
  ["a correction that was corrected since", [[same, tell("my-bot", "4 --replaces Office-1"), tell("my-bot", "5 --replaces Office-2")].join("\n")], tell("my-bot", "4 --replaces Office-1"), /^Line 1\. .* change --replaces Office-1 to --replaces Office-3 in this line /],
  ["that correction, sent the way the page says", [[same, tell("my-bot", "4 --replaces Office-1"), tell("my-bot", "5 --replaces Office-2")].join("\n")], tell("my-bot", "4 --replaces Office-3"), "my-bot: 6 4 5 4"],
  ["an early number again, after the final one", [[snow, tell("my-bot", "4 --draft"), tell("my-bot", 6)].join("\n")], tell("my-bot", "4 --draft"), "my-bot: 4 6"],
  ["that number, sent the way the page says", [[same, tell("my-bot", "4 --replaces Office-1")].join("\n")], tell("my-bot", "6 --replaces Office-2"), "my-bot: 6 4 6"],
  ["every report so far, and a new one", [[same, tell("my-bot", "4 --replaces Office-1")].join("\n")], [tell("my-bot", 6), tell("my-bot", "4 --replaces Office-1"), tell("my-bot", "3 --replaces Office-2")].join("\n"), "my-bot: 6 4 3"],
  ["a score for a bot this page gave another name", [other(snow, "day-bot"), [other(rain, "rain-bot"), "my-bot"]], tell("my-bot", 2), "rain-bot: 2"],
  ["a score for a name two bots had", [snow, [other(rain, "rain-bot"), "my-bot"]], tell("my-bot", 2), /^2 bots here match the name my-bot\. Nothing was changed\. my-bot is about Day\. rain-bot is about Day\. /],
  ["scores for one bot under both its names", [[other(rain, "rain-bot"), "my-bot"]], [tell("my-bot", 2), tell("rain-bot", 3)].join("\n"), /^Your lines use my-bot and rain-bot for the same bot\. Nothing was changed\. /],
  ["scores for one bot under both its names, with another bot that has its rule", [[[other(rain, "rain-bot"), tell("rain-bot", 1)].join("\n"), "my-bot"], other(rain, "port-copy")], [tell("rain-bot", 2), tell("my-bot", 3)].join("\n"), /^Your lines use rain-bot and my-bot for the same bot\. Nothing was changed\. /],
  ["a score for a bot, and its whole copy under another name", [[other(rain, "rain-bot"), "my-bot"]], [tell("my-bot", 2), other(rain, "rain-bot"), tell("rain-bot", 3)].join("\n"), /^Your lines use my-bot and rain-bot for the same bot\. Nothing was changed\. /],
  ["a score for a bot, and its whole copy under the name it came with", [[other(rain, "rain-bot"), "my-bot"]], [tell("rain-bot", 2), rain].join("\n"), /^Your lines use rain-bot and my-bot for the same bot\. Nothing was changed\. /],
  ["a score for a bot, and a whole new one with the name it came with", [[other(rain, "rain-bot"), "my-bot"]], [tell("rain-bot", 2), same].join("\n"), "rain-bot: 2, my-bot: 6"],
  ["scores for two bots with one rule", [snow, other(snow, "b-bot")], [tell("my-bot", 6), other(same, "b-bot")].join("\n"), "my-bot: 6, b-bot: 6"],
  ["a report after a chat's words for a sample", [snow], `Yours is in the right format:\n${tell("my-bot", 6)}`, /^These reports looked like samples/],
  ["a report before its own rule", [snow], [tell("my-bot", 6), snow].join("\n"), /^The page couldn’t find a rule at the start\. Nothing was saved\. /],
  ["a time of day", [snow.replace("5", "795 minutes")], tell("my-bot", "1:15 PM"), /^Line 1\. .*795/s],
];
for (const [what, here, text, want] of dayTwo) {
  const open = here.map((l) => (typeof l === "string" ? pasted(l, []).all[0] : { ...pasted(l[0], []).all[0], also: l.slice(1) })), before = JSON.stringify(open);
  const sets = pasted(text, open).all, wrong = sets.find((b) => b.wrong);
  const got = wrong ? wrong.wrong : sets.map((b) => `${b.name}: ${b.reports.map((r) => String(Number(r.value))).join(" ")}`.trim()).join(", ");
  if (want instanceof RegExp ? !want.test(got) : got !== want) throw new Error(`Pasting ${what} for a bot that's here gave\n${got}\ninstead of ${want}`);
  const mine = wrong ? new Map() : already(sets, open);
  if (!wrong && sets.some((b) => b.had && mine.get(b) !== b.had)) throw new Error(`Pasting ${what} added a report to another bot`);
  if (JSON.stringify(open) !== before) throw new Error(`Pasting ${what} changed a bot before every line was checked`);
}
console.log(`${requests.length} requests, ${answered} answered and ${requests.length - answered} refused, all with the same bytes. ${checked} answers were worked out here too, ${decimals} of them with decimals`);
console.log(`The page keeps every one of those bots a report at a time, with the program's answers. ${switched} said 45 for 4.5, and give the same answers in plain numbers`);
console.log("The page leaves out the lines the program suggests");
console.log(`${cases.length} pastes, and every report counts in its own bot or not at all. ${matches.length} more, next to bots that were here already. ${dayTwo.length} with reports only`);
