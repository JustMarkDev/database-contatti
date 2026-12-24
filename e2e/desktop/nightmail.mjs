import { once } from "node:events";
import { createServer } from "node:http";
import { randomUUID } from "node:crypto";

const MIB = 1024 * 1024;

export async function startNightmail(files) {
  const attachments = new Map();
  const campaigns = new Map();
  const refused = [];
  const problem = (status, code, message) => ({
    status,
    body: { error: { code, message, retryable: false } },
  });
  const emailBytes = (ids = []) =>
    ids.reduce((sum, id) => sum + (attachments.get(id)?.bytes.length ?? 0), 0);
  const accept = (draft) => {
    const cids = [...(draft.html ?? "").matchAll(/cid:([\w.@-]+)/g)].map((match) => match[1]);
    const known = (draft.attachments ?? []).map((id) => attachments.get(id)?.contentId);
    if (cids.some((cid) => !known.includes(cid))) {
      return problem(422, "CAMPAIGN_CONTENT_INVALID", "cid senza allegato");
    }
    if (/<img[^>]+src=["']?(data:|file:)/i.test(draft.html ?? "")) {
      return problem(422, "CAMPAIGN_CONTENT_INVALID", "immagine non pubblicabile");
    }
    if (emailBytes(draft.attachments) > 25 * MIB) {
      return problem(413, "ATTACHMENTS_TOO_LARGE", "oltre 25 MiB di allegati");
    }
    return null;
  };

  function answer(method, path, body) {
    if (path === "/v1/settings/workspace") {
      return { body: { name: "E2E", postalAddress: "Via Roma 1, Milano" } };
    }
    if (path === "/v1/domains") {
      return { body: { data: [{ name: "example.org", sending: "verified" }] } };
    }
    if (path === "/v1/emails/preview") {
      return { body: { previews: body.clients.map((client) => ({ client, html: body.html })) } };
    }
    if (path === "/v1/attachments" && method === "POST") {
      const bytes = Buffer.from(body.content, "base64");
      if (bytes.length > 8 * MIB) return problem(413, "ATTACHMENT_TOO_LARGE", "oltre 8 MiB");
      const id = `att_${randomUUID()}`;
      attachments.set(id, { ...body, id, bytes });
      return { status: 201, body: { ...body, id, content: undefined } };
    }
    const asset = /^\/v1\/attachments\/([^/]+)\/content$/.exec(path);
    if (asset) return { body: { ...attachments.get(asset[1]), bytes: undefined } };
    if (path === "/v1/campaigns" && method === "POST") {
      const error = accept(body);
      if (error) return error;
      const id = `cmp_${randomUUID()}`;
      const campaign = { id, state: "draft", revision: 1, draft: body };
      campaigns.set(id, campaign);
      return { status: 201, body: campaign };
    }
    const one = /^\/v1\/campaigns\/([^/]+)(\/preview)?$/.exec(path);
    const campaign = one && campaigns.get(one[1]);
    if (campaign && one[2]) return { body: { html: campaign.draft.html, text: "" } };
    if (campaign && method === "PATCH") {
      const error = accept(body.draft);
      if (error) return error;
      campaign.draft = body.draft;
      campaign.revision += 1;
    }
    if (campaign) return { body: campaign };
    return { body: { data: [] } };
  }

  const server = createServer(async (request, response) => {
    const { pathname } = new URL(request.url, "http://localhost");
    if (pathname.startsWith("/foto/")) {
      const file = files.get(pathname.slice(6));
      response.writeHead(file ? 200 : 404);
      response.end(file);
      return;
    }
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const text = Buffer.concat(chunks).toString("utf8");
    const { status = 200, body } = answer(request.method, pathname, text ? JSON.parse(text) : null);
    if (status >= 400) refused.push(body.error.message);
    response.writeHead(status, { "content-type": "application/json" });
    response.end(JSON.stringify(body));
  });
  await once(server.listen(0, "127.0.0.1"), "listening");
  return {
    url: `http://127.0.0.1:${server.address().port}`,
    attachments,
    campaigns,
    refused,
    emailBytes,
    reset() {
      attachments.clear();
      campaigns.clear();
      refused.length = 0;
    },
    close: () => server.close(),
  };
}
