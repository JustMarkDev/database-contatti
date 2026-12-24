import { beforeEach, expect, test } from "vite-plus/test";
import {
  aiChoice,
  loadOpenCodePrefs,
  saveOpenCodePrefs,
  withOpenCodePrefs,
  restoreOpenCodePrefs,
} from "./opencodePrefs";

beforeEach(() => localStorage.clear());

test("aiChoice sends only what Settings has saved", () => {
  expect(aiChoice()).toEqual({});
  saveOpenCodePrefs({ model: "opencode-go/muse-spark-1.3-contributor", effort: "high" });
  expect(aiChoice()).toEqual({
    aiModel: "opencode-go/muse-spark-1.3-contributor",
    aiEffort: "high",
  });
  saveOpenCodePrefs({ model: null, effort: null });
  expect(aiChoice()).toEqual({});
});

test("ignores saved preferences that are not non-empty strings", () => {
  localStorage.setItem("opencode_prefs", JSON.stringify({ model: 123, effort: true }));
  expect(loadOpenCodePrefs()).toEqual({ model: null, effort: null });
  expect(aiChoice()).toEqual({});
  expect(withOpenCodePrefs({ mode: "fill" })).toEqual({ mode: "fill" });
  localStorage.setItem(
    "opencode_prefs",
    JSON.stringify({ model: ["x"], effort: { name: "high" } }),
  );
  expect(loadOpenCodePrefs()).toEqual({ model: null, effort: null });
});

test("restores the saved effort only when the browser copy is empty", () => {
  localStorage.clear();
  restoreOpenCodePrefs({ model: null, effort: null });
  expect(localStorage.getItem("opencode_prefs")).toBeNull();
  restoreOpenCodePrefs({ model: "opencode-go/deepseek-v4.1-flash", effort: "max" });
  expect(loadOpenCodePrefs()).toEqual({ model: "opencode-go/deepseek-v4.1-flash", effort: "max" });
  restoreOpenCodePrefs({ model: "opencode/altro", effort: "low" });
  expect(loadOpenCodePrefs().effort).toBe("max");
});
