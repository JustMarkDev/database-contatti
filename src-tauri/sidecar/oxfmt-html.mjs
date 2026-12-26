import binding from "oxfmt-native-binding";

process.env.NAPI_RS_NATIVE_LIBRARY_PATH = binding;
const { format } = await import("oxfmt");

const chunks = [];
for await (const chunk of process.stdin) chunks.push(chunk);
const result = await format("email.html", Buffer.concat(chunks).toString("utf8"), {
  printWidth: 320,
});
if (result.errors.length > 0) process.exit(1);
process.stdout.write(result.code);
