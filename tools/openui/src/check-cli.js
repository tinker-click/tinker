// tinker.eval's openui-lang check: a JSON array of programs on stdin, a JSON
// array with the problems of each on stdout ([] for a program that is fine).

import { check } from "./check.js";

process.env.OPENUI_TELEMETRY_DISABLED = "1";
process.env.DO_NOT_TRACK = "1";

let input = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", (d) => (input += d));
process.stdin.on("end", () => {
  const programs = JSON.parse(input);
  process.stdout.write(JSON.stringify(programs.map((code) => check(code))));
});
