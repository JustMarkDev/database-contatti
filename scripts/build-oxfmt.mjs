import { build, file, resolveSync } from "bun";
import { execFileSync } from "node:child_process";
import { mkdirSync, statSync } from "node:fs";
import { dirname, join } from "node:path";

const root = dirname(import.meta.dir);
const entry = join(root, "src-tauri/sidecar/oxfmt-html.mjs");
const triple =
  process.env.TARGET ?? /host: (\S+)/.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))[1];
const extension = triple.includes("windows") ? ".exe" : "";
const output = join(root, "src-tauri/binaries", `oxfmt-${triple}${extension}`);

const [arch] = triple.split("-");
const platform = triple.includes("windows")
  ? "win32"
  : triple.includes("darwin")
    ? "darwin"
    : "linux";
const suffix = { win32: "-msvc", darwin: "", linux: triple.includes("musl") ? "-musl" : "-gnu" };
const native = `${platform}-${arch === "aarch64" ? "arm64" : "x64"}${suffix[platform]}`;

const changed = (path) => {
  try {
    return statSync(path).mtimeMs;
  } catch {
    return 0;
  }
};

const inputs = [entry, import.meta.path, join(root, "bun.lock")];
if (changed(output) < Math.max(...inputs.map(changed))) {
  mkdirSync(dirname(output), { recursive: true });
  const unused =
    /^(svelte|@astrojs\/|prettier-plugin-|@prettier\/plugin-|@[\w-]+\/prettier-plugin-)/;
  const oxfmt = dirname(resolveSync("oxfmt/package.json", root));
  const result = await build({
    entrypoints: [entry],
    compile: { outfile: output },
    minify: true,
    plugins: [
      {
        name: "oxfmt-for-html",
        setup(bundle) {
          bundle.onResolve({ filter: /^oxfmt-native-binding$/ }, () => ({
            path: resolveSync(`@oxfmt/binding-${native}/oxfmt.${native}.node`, oxfmt),
            namespace: "native",
          }));
          bundle.onLoad({ filter: /.*/, namespace: "native" }, async ({ path }) => ({
            contents: await file(path).bytes(),
            loader: "file",
          }));
          bundle.onResolve({ filter: unused }, ({ path }) => ({ path, namespace: "unused" }));
          bundle.onLoad({ filter: /.*/, namespace: "unused" }, () => ({
            contents: "module.exports = {};",
            loader: "js",
          }));
        },
      },
    ],
  });
  if (!result.success) throw new AggregateError(result.logs, "oxfmt non compilato");
}
