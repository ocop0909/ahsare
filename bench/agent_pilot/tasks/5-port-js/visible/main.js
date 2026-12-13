const fs = require("fs");
const counts = new Map();
for (const line of fs.readFileSync("access.log", "utf8").split("\n")) {
  const parts = line.trim().split(/\s+/);
  if (parts.length < 3) continue;
  const [method, path, status] = parts;
  if (method !== "GET" && method !== "POST") continue;
  const key = path + " " + status;
  counts.set(key, (counts.get(key) || 0) + 1);
}
const keys = [...counts.keys()].sort();
for (const k of keys) console.log(k + " " + counts.get(k));
console.log("total " + [...counts.values()].reduce((a, b) => a + b, 0));
