// Records helios-core's MicrosoftAuth and MojangRestAPI auth calls (the Node originals) against a
// scripted local mock server and writes src-tauri/tests/fixtures/msauth_golden.json, which
// src-tauri/tests/msauth_golden.rs replays against the Rust port.
// No real Microsoft/Xbox/Mojang server is contacted and every token below is an obvious fake.
//   node scripts/record-msauth-golden.js
const fs = require("fs");
const http = require("http");
const path = require("path");
const got = require("got").default;
const { MicrosoftAuth } = require("helios-core/microsoft");
const { MojangRestAPI } = require("helios-core/mojang");

const OUT = path.join(__dirname, "..", "src-tauri", "tests", "fixtures", "msauth_golden.json");
const j = (o) => JSON.stringify(o);
const ok = (body, status = 200) => ({ status, body: typeof body === "string" ? body : j(body) });

/** Answers the n-th request with the n-th scripted response (404 after) and logs what it saw. */
function mock(responses) {
  const seen = [];
  const server = http.createServer((req, res) => {
    let raw = "";
    req.on("data", (c) => (raw += c));
    req.on("end", () => {
      const ct = req.headers["content-type"];
      let body = raw;
      if (raw && ct && ct.startsWith("application/json")) body = JSON.parse(raw);
      const hdr = {};
      for (const k of ["content-type", "accept", "authorization"]) if (req.headers[k] !== undefined) hdr[k] = req.headers[k];
      seen.push({ method: req.method, path: req.url, headers: hdr, body });
      const r = responses[seen.length - 1] || { status: 404, body: "" };
      res.writeHead(r.status, { "Content-Type": "application/json", ...(r.headers || {}) });
      res.end(r.body);
    });
  });
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve({ server, seen, base: `http://127.0.0.1:${server.address().port}` })));
}

function norm(r) {
  const o = { responseStatus: r.responseStatus, error: r.error !== undefined };
  if (r.data !== undefined) o.data = r.data;
  for (const k of ["microsoftErrorCode", "mojangErrorCode", "isInternalError"]) if (k in r) o[k] = r[k];
  return o;
}

const FAKE = { code: "FAKE_AUTH_CODE", refresh: "FAKE_MS_REFRESH_TOKEN", ms: "FAKE_MS_ACCESS_TOKEN", xbl: "FAKE_XBL_TOKEN", xsts: "FAKE_XSTS_TOKEN", mc: "FAKE_MC_ACCESS_TOKEN" };
const xblOk = { IssueInstant: "x", NotAfter: "y", Token: FAKE.xbl, DisplayClaims: { xui: [{ uhs: "FAKE_UHS" }] } };
const xstsOk = { IssueInstant: "x", NotAfter: "y", Token: FAKE.xsts, DisplayClaims: { xui: [{ uhs: "FAKE_UHS" }] } };
const tokenOk = { token_type: "Bearer", scope: "XboxLive.signin", expires_in: 86400, access_token: FAKE.ms, refresh_token: FAKE.refresh };
const mcOk = { username: "fake-uuid", roles: [], access_token: FAKE.mc, token_type: "Bearer", expires_in: 86400 };
const profileOk = { id: "00000000000000000000000000000000", name: "FakePlayer", skins: [], capes: [] };
const xerr = (n) => ok({ Identity: "0", XErr: n, Message: "", Redirect: "https://example.invalid/" }, 401);

const ms = (name, op, args, responses, extra = {}) => ({ name, api: "ms", op, args, responses, ...extra });
const mj = (name, op, args, responses, extra = {}) => ({ name, api: "mojang", op, args, responses, ...extra });

const scenarios = [
  ms("token auth ok", "getAccessToken", [FAKE.code, false, "FAKE_CLIENT_ID"], [ok(tokenOk)]),
  ms("token refresh ok", "getAccessToken", [FAKE.refresh, true, "FAKE_CLIENT_ID"], [ok(tokenOk)]),
  ms("token refresh expired (invalid_grant)", "getAccessToken", [FAKE.refresh, true, "FAKE_CLIENT_ID"], [ok({ error: "invalid_grant", error_description: "The refresh token has expired." }, 400)]),
  ms("token 500 html", "getAccessToken", [FAKE.code, false, "FAKE_CLIENT_ID"], [ok("<html>oops</html>", 500)]),
  ms("token 200 invalid json", "getAccessToken", [FAKE.code, false, "FAKE_CLIENT_ID"], [ok("not json")]),
  ms("token 200 empty body", "getAccessToken", [FAKE.code, false, "FAKE_CLIENT_ID"], [ok("")]),
  ms("token 204", "getAccessToken", [FAKE.code, false, "FAKE_CLIENT_ID"], [{ status: 204, body: "" }]),
  ms("token 400 with XErr", "getAccessToken", [FAKE.code, false, "FAKE_CLIENT_ID"], [xerr(2148916233)]),
  ms("token connection refused", "getAccessToken", [FAKE.code, false, "FAKE_CLIENT_ID"], [], { refused: true }),
  ms("token special chars in code", "getAccessToken", ["a b&c=d+é/?", false, "FAKE_CLIENT_ID"], [ok(tokenOk)]),

  ms("xbl ok", "getXBLToken", [FAKE.ms], [ok(xblOk)]),
  ms("xbl 400", "getXBLToken", [FAKE.ms], [ok({ error: "bad" }, 400)]),
  ms("xbl 500 not retried (POST)", "getXBLToken", [FAKE.ms], [ok("", 500), ok(xblOk)]),
  ms("xbl undefined token", "getXBLToken", [null], [ok(xblOk)]),

  ms("xsts ok", "getXSTSToken", [xblOk], [ok(xstsOk)]),
  ms("xsts no xbox account", "getXSTSToken", [xblOk], [xerr(2148916233)]),
  ms("xsts banned country", "getXSTSToken", [xblOk], [xerr(2148916235)]),
  ms("xsts under 18", "getXSTSToken", [xblOk], [xerr(2148916238)]),
  ms("xsts unknown XErr", "getXSTSToken", [xblOk], [xerr(2148916227)]),
  ms("xsts XErr as string", "getXSTSToken", [xblOk], [xerr("2148916233")]),
  ms("xsts 401 empty body", "getXSTSToken", [xblOk], [ok("", 401)]),
  ms("xsts 401 non-json", "getXSTSToken", [xblOk], [ok("denied", 401)]),
  ms("xsts 401 null body", "getXSTSToken", [xblOk], [ok("null", 401)]),
  ms("xsts xbl response without Token", "getXSTSToken", [{ DisplayClaims: {} }], [ok(xstsOk)]),
  ms("xsts null xbl response", "getXSTSToken", [null], [ok(xstsOk)]),

  ms("mc ok", "getMCAccessToken", [xstsOk], [ok(mcOk)]),
  ms("mc xsts without DisplayClaims", "getMCAccessToken", [{ Token: FAKE.xsts }], [ok(mcOk)]),
  ms("mc xsts with empty xui", "getMCAccessToken", [{ Token: FAKE.xsts, DisplayClaims: { xui: [] } }], [ok(mcOk)]),
  ms("mc xsts without uhs", "getMCAccessToken", [{ Token: FAKE.xsts, DisplayClaims: { xui: [{}] } }], [ok(mcOk)]),
  ms("mc 401", "getMCAccessToken", [xstsOk], [ok({ path: "/authentication/login_with_xbox", error: "UnauthorizedOperationException" }, 401)]),
  ms("mc 403 not retried (POST)", "getMCAccessToken", [xstsOk], [ok("", 403), ok(mcOk)]),

  ms("profile ok", "getMCProfile", [FAKE.mc], [ok(profileOk)]),
  ms("profile 404 (no minecraft entitlement)", "getMCProfile", [FAKE.mc], [ok({ path: "/minecraft/profile", errorType: "NOT_FOUND", error: "NOT_FOUND" }, 404)]),
  ms("profile 401", "getMCProfile", [FAKE.mc], [ok({ error: "x" }, 401)]),
  ms("profile 500 then ok (GET retried)", "getMCProfile", [FAKE.mc], [ok("", 500), ok(profileOk)]),
  ms("profile 500 three times", "getMCProfile", [FAKE.mc], [ok("", 500), ok("", 500), ok("", 500), ok(profileOk)]),
  ms("profile 429 then 503 then ok", "getMCProfile", [FAKE.mc], [ok("", 429), ok("", 503), ok(profileOk)]),
  ms("profile 408 then ok", "getMCProfile", [FAKE.mc], [ok("", 408), ok(profileOk)]),
  ms("profile 404 not retried", "getMCProfile", [FAKE.mc], [ok("", 404), ok(profileOk)]),
  ms("profile connection refused (retried)", "getMCProfile", [FAKE.mc], [], { refused: true }),
  ms("profile 200 invalid json", "getMCProfile", [FAKE.mc], [ok("nope")]),

  mj("authenticate ok", "authenticate", ["fake@example.invalid", "FAKE_PASSWORD", "FAKE_CLIENT_TOKEN"], [ok({ accessToken: "FAKE_MOJANG_ACCESS", clientToken: "FAKE_CLIENT_TOKEN", selectedProfile: { id: "fakeid", name: "FakePlayer" }, availableProfiles: [] })]),
  mj("authenticate without client token", "authenticate", ["fake@example.invalid", "FAKE_PASSWORD", null], [ok({ accessToken: "FAKE_MOJANG_ACCESS", clientToken: "FAKE_GENERATED", selectedProfile: null })]),
  mj("authenticate custom agent and no requestUser", "authenticate", ["u", "p", "c", false, { name: "Scrolls", version: 2 }], [ok({ accessToken: "FAKE" })]),
  mj("authenticate 200 invalid json", "authenticate", ["u", "p", "c"], [ok("nope")]),
  mj("authenticate 200 empty body", "authenticate", ["u", "p", "c"], [ok("")]),
  mj("authenticate connection refused", "authenticate", ["u", "p", "c"], [], { refused: true }),
  mj("authenticate host not found", "authenticate", ["u", "p", "c"], [], { hostNotFound: true }),
  mj("authenticate 500 not retried", "authenticate", ["u", "p", "c"], [ok("", 500), ok({})]),
  mj("authenticate error body null", "authenticate", ["u", "p", "c"], [ok("null", 400)]),
  mj("authenticate error body empty", "authenticate", ["u", "p", "c"], [ok("", 400)]),
  mj("authenticate error body non-json", "authenticate", ["u", "p", "c"], [ok("<html>", 502)]),
  mj("authenticate error body array", "authenticate", ["u", "p", "c"], [ok("[1]", 400)]),
  mj("authenticate Forbidden without message", "authenticate", ["u", "p", "c"], [ok({ error: "ForbiddenOperationException" }, 403)]),
  mj("authenticate Forbidden unknown message", "authenticate", ["u", "p", "c"], [ok({ error: "ForbiddenOperationException", errorMessage: "Other" }, 403)]),
  mj("authenticate IllegalArgument unknown message", "authenticate", ["u", "p", "c"], [ok({ error: "IllegalArgumentException", errorMessage: "Other" }, 400)]),
  ...[
    ["Method Not Allowed", {}, 405],
    ["Not Found", {}, 404],
    ["Unsupported Media Type", {}, 415],
    ["ForbiddenOperationException", { cause: "UserMigratedException", errorMessage: "Invalid credentials. Invalid username or password." }, 403],
    ["ForbiddenOperationException", { errorMessage: "Invalid credentials. Invalid username or password." }, 403],
    ["ForbiddenOperationException", { errorMessage: "Invalid credentials." }, 403],
    ["ForbiddenOperationException", { errorMessage: "Invalid token." }, 403],
    ["ForbiddenOperationException", { errorMessage: "Forbidden" }, 403],
    ["IllegalArgumentException", { errorMessage: "Access token already has a profile assigned." }, 400],
    ["IllegalArgumentException", { errorMessage: "Invalid salt version" }, 400],
    ["ResourceException", {}, 410],
    ["GoneException", {}, 410],
    ["SomethingElse", {}, 400],
  ].map(([error, rest, status]) => mj(`authenticate error ${error} ${rest.cause || rest.errorMessage || ""}`.trim(), "authenticate", ["u", "p", "c"], [ok({ error, ...rest }, status)])),

  mj("validate 204", "validate", ["FAKE_ACCESS", "FAKE_CLIENT_TOKEN"], [{ status: 204, body: "" }]),
  mj("validate 200", "validate", ["FAKE_ACCESS", "FAKE_CLIENT_TOKEN"], [ok("")]),
  mj("validate 403", "validate", ["FAKE_ACCESS", "FAKE_CLIENT_TOKEN"], [ok({ error: "ForbiddenOperationException", errorMessage: "Invalid token." }, 403)]),
  mj("validate 401", "validate", ["FAKE_ACCESS", "FAKE_CLIENT_TOKEN"], [ok({ error: "Not Found" }, 401)]),
  mj("validate 500", "validate", ["FAKE_ACCESS", "FAKE_CLIENT_TOKEN"], [ok("", 500)]),
  mj("validate null client token", "validate", ["FAKE_ACCESS", null], [{ status: 204, body: "" }]),
  mj("validate connection refused", "validate", ["FAKE_ACCESS", "c"], [], { refused: true }),
  mj("validate host not found", "validate", ["FAKE_ACCESS", "c"], [], { hostNotFound: true }),
  mj("validate 200 invalid json", "validate", ["FAKE_ACCESS", "c"], [ok("nope")]),

  mj("refresh ok", "refresh", ["FAKE_ACCESS", "FAKE_CLIENT_TOKEN"], [ok({ accessToken: "FAKE_NEW_ACCESS", clientToken: "FAKE_CLIENT_TOKEN", selectedProfile: { id: "fakeid", name: "FakePlayer" } })]),
  mj("refresh requestUser false", "refresh", ["FAKE_ACCESS", "FAKE_CLIENT_TOKEN", false], [ok({ accessToken: "FAKE_NEW_ACCESS" })]),
  mj("refresh invalid token", "refresh", ["FAKE_ACCESS", "FAKE_CLIENT_TOKEN"], [ok({ error: "ForbiddenOperationException", errorMessage: "Invalid token." }, 403)]),
  mj("refresh 200 invalid json", "refresh", ["FAKE_ACCESS", "c"], [ok("nope")]),

  mj("invalidate ok", "invalidate", ["FAKE_ACCESS", "FAKE_CLIENT_TOKEN"], [{ status: 204, body: "" }]),
  mj("invalidate 403", "invalidate", ["FAKE_ACCESS", "FAKE_CLIENT_TOKEN"], [ok({ error: "ForbiddenOperationException", errorMessage: "Invalid token." }, 403)]),
  mj("invalidate 500", "invalidate", ["FAKE_ACCESS", "FAKE_CLIENT_TOKEN"], [ok("", 500)]),
  mj("invalidate connection refused", "invalidate", ["FAKE_ACCESS", "c"], [], { refused: true }),
];

async function run(sc) {
  const m = await mock(sc.responses);
  let base = m.base;
  if (sc.refused) base = "http://127.0.0.1:1";
  if (sc.hostNotFound) base = "http://nonexistent.invalid";
  MicrosoftAuth.TOKEN_ENDPOINT = `${base}/token`;
  MicrosoftAuth.XBL_AUTH_ENDPOINT = `${base}/xbl`;
  MicrosoftAuth.XSTS_AUTH_ENDPOINT = `${base}/xsts`;
  MicrosoftAuth.MC_AUTH_ENDPOINT = `${base}/mcauth`;
  MicrosoftAuth.MC_PROFILE_ENDPOINT = `${base}/profile`;
  // `authClient` captured its prefixUrl when the class loaded: rebuild it.
  MojangRestAPI.authClient = got.extend({ prefixUrl: `${base}/auth`, responseType: "json", retry: 0 });
  let result;
  try {
    const api = sc.api === "ms" ? MicrosoftAuth : MojangRestAPI;
    result = { returned: norm(await api[sc.op](...sc.args)) };
  } catch (e) {
    result = { threw: e.constructor.name };
  }
  m.server.close();
  return { ...sc, ...result, requests: m.seen };
}

(async () => {
  const out = [];
  for (const sc of scenarios) {
    out.push(await run(sc));
    process.stderr.write(`recorded: ${sc.name}\n`);
  }
  fs.writeFileSync(OUT, JSON.stringify({ scenarios: out }, null, 1) + "\n");
  process.stderr.write(`wrote ${out.length} scenarios to ${OUT}\n`);
  process.exit(0);
})();
