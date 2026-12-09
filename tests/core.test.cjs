const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const ts = require("typescript");

// Compile pure TypeScript modules in memory using the project's existing compiler.
const cache = new Map();
function load(name) {
  const filename = path.resolve(__dirname, "../src", name + ".ts");
  if (cache.has(filename)) return cache.get(filename);
  const source = ts.transpileModule(fs.readFileSync(filename, "utf8"), {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2020,
      esModuleInterop: true,
    },
  }).outputText;
  const module = { exports: {} };
  cache.set(filename, module.exports);
  const localRequire = (request) =>
    request.endsWith(".json")
      ? require(path.resolve(path.dirname(filename), request))
      : request.startsWith(".")
        ? load(request.replace(/^\.\//, ""))
        : require(request);
  new Function("require", "module", "exports", source)(
    localRequire,
    module,
    module.exports,
  );
  return module.exports;
}

const { collectDescendantIds, launcherIdentity, folderLabels } =
  load("workspace");
const { buildSearchKey, matchesSearch } = load("search");
const { normalizeData } = load("appModel");

test("deep reverse-ordered folders and corrupt cycles terminate", () => {
  const items = Array.from({ length: 6000 }, (_, id) => ({
    id: String(id),
    parentId: id ? String(id - 1) : null,
  })).reverse();
  assert.equal(collectDescendantIds(items, "0").size, 6000);
  items[5999].parentId = "5999";
  assert.equal(collectDescendantIds(items, "0").size, 6000);
});
test("identity preserves arguments and URL path case", () => {
  assert.equal(
    launcherIdentity("C:/App.exe", "--one"),
    launcherIdentity("c:\\app.exe", "--one"),
  );
  assert.notEqual(
    launcherIdentity("C:/App.exe", "--one"),
    launcherIdentity("C:/App.exe", "--two"),
  );
  assert.notEqual(
    launcherIdentity("https://a.test/Path"),
    launcherIdentity("https://a.test/path"),
  );
});
test("folder labels preserve user text", () => {
  assert.equal(
    folderLabels([
      { id: "a", name: "设置" },
      { id: "b", parentId: "a", name: "Settings" },
    ]).get("b"),
    "设置 / Settings",
  );
});
test("search supports Chinese phrases, initials and literal text", () => {
  for (const [name, query] of [
    ["微信", "wx"],
    ["Visual Studio Code", "vsc"],
    ["重庆工具", "cqgj"],
    ["重复文件", "cfwj"],
  ]) {
    assert.ok(
      matchesSearch(name, buildSearchKey(name), query),
      `${name}: ${query}`,
    );
    assert.ok(matchesSearch(name, buildSearchKey(name), name));
  }
});
test("legacy normalization retains schedules and user content", () => {
  const data = normalizeData({
    version: 1,
    categories: [{ id: "work", name: "设置", order: 0, color: "red" }],
    items: [
      {
        id: "a",
        name: "文件夹",
        path: "C:/app.exe",
        categoryId: "work",
        schedule: {
          enabled: true,
          mode: "daily",
          dailyTimes: ["08:00"],
          weekdays: [2],
          intervalMinutes: 30,
        },
      },
    ],
    settings: { hotkey: "Alt+R", defaultMemoCategoryId: "work" },
  });
  assert.equal(data.items[0].schedule.enabled, true);
  assert.deepEqual(data.items[0].schedule.dailyTimes, ["08:00"]);
  assert.equal(data.categories[0].name, "设置");
  assert.equal(data.items[0].name, "文件夹");
});
