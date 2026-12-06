// Records app/assets/js/authmanager.js (the Node original, real configmanager.js and helios-core) against a
// scripted local mock server and a temp launcher dir into tests/fixtures/authmanager_golden.json.
// Run from the repo root:
//   NODE_MODULES=<a node_modules with helios-core, got, fs-extra, toml, lodash.merge> node src-tauri/tests/record/authmanager_golden.js
// No real Microsoft/Xbox/Mojang server is contacted; every token and the password below are obvious fakes.
// `new Date()` is frozen at NOW. Rust replays this in tests/authmanager_golden.rs.
const fs = require("fs"), http = require("http"), os = require("os"), path = require("path");
const NM = process.env.NODE_MODULES || path.join(__dirname, "../../../node_modules");
process.env.NODE_PATH = NM;
const Module = require("module");
Module._initPaths();

const TMP = fs.mkdtempSync(path.join(os.tmpdir(), "rl-authmanager-"));
const CFG = path.join(TMP, "config.json");
const _load = Module._load;
Module._load = function (req, ...a) { return req === "@electron/remote" ? { app: { getPath: () => TMP } } : _load.call(this, req, ...a); };

const NOW = 1700000000000;
const RealDate = Date;
global.Date = class extends RealDate { constructor(...a) { a.length ? super(...a) : super(NOW); } };

const got = require("got").default;
const { MicrosoftAuth } = require("helios-core/microsoft");
const { MojangRestAPI } = require("helios-core/mojang");
const JS = path.join(__dirname, "../../../app/assets/js");
console.error("helios-core from", require.resolve("helios-core/microsoft"));
const OUT = path.join(__dirname, "../fixtures/authmanager_golden.json");

const j = JSON.stringify;
const ok = (body, status = 200) => ({ status, body: typeof body === "string" ? body : j(body) });

function mock(responses) {
  const seen = [];
  const server = http.createServer((req, res) => {
    let raw = "";
    req.on("data", (c) => (raw += c));
    req.on("end", () => {
      const ct = req.headers["content-type"];
      const body = raw && ct && ct.startsWith("application/json") ? JSON.parse(raw) : raw;
      const hdr = {};
      for (const k of ["content-type", "accept", "authorization"]) if (req.headers[k] !== undefined) hdr[k] = req.headers[k];
      seen.push({ method: req.method, path: req.url, headers: hdr, body });
      const r = responses[seen.length - 1] || { status: 404, body: "" };
      res.writeHead(r.status, { "Content-Type": "application/json" });
      res.end(r.body);
    });
  });
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve({ server, seen, base: `http://127.0.0.1:${server.address().port}` })));
}

// ---- fixtures: fake data ----
const T = NOW;
const baseCfg = (o) => ({
  settings: { game: { resWidth: 1280, resHeight: 720, fullscreen: false, autoConnect: true, CloseOnLaunch: false, launchDetached: true }, launcher: { allowPrerelease: false, dataDirectory: "/data" } },
  newsCache: { date: null, content: null, dismissed: false },
  clientToken: null, selectedServer: null, selectedAccount: null, authenticationDatabase: {}, modConfigurations: [], javaConfig: {}, ...o,
});
const moj = (id, o) => ({ type: "mojang", accessToken: `FAKE_ACCESS_${id}`, username: `${id}@example.invalid`, uuid: id, displayName: `Player${id}`, ...o });
const msa = (id, o = {}) => ({ type: "microsoft", accessToken: `FAKE_MC_${id}`, username: `Name${id}`, uuid: id, displayName: `Name${id}`, expiresAt: T + 1e6, microsoft: { access_token: `FAKE_MS_${id}`, refresh_token: `FAKE_REFRESH_${id}`, expires_at: T + 1e6, ...o.microsoft }, ...o, });
const db = (accs, selected, clientToken = null) => baseCfg({ clientToken, selectedAccount: selected, authenticationDatabase: Object.fromEntries(accs.map((a) => [a.uuid, a])) });

const xblOk = { IssueInstant: "x", NotAfter: "y", Token: "FAKE_XBL_TOKEN", DisplayClaims: { xui: [{ uhs: "FAKE_UHS" }] } };
const xstsOk = { IssueInstant: "x", NotAfter: "y", Token: "FAKE_XSTS_TOKEN", DisplayClaims: { xui: [{ uhs: "FAKE_UHS" }] } };
const tokenOk = { token_type: "Bearer", scope: "XboxLive.signin", expires_in: 86400, access_token: "FAKE_NEW_MS_ACCESS", refresh_token: "FAKE_NEW_MS_REFRESH" };
const mcOk = { username: "fake", roles: [], access_token: "FAKE_NEW_MC_ACCESS", token_type: "Bearer", expires_in: 3600 };
const profileOk = { id: "ffffffffffffffffffffffffffffffff", name: "FakeProfile", skins: [], capes: [] };
const xerr = (n) => ok({ Identity: "0", XErr: n, Message: "", Redirect: "https://example.invalid/" }, 401);
const fullFlow = [ok(xblOk), ok(xstsOk), ok(mcOk), ok(profileOk)]; // MC_REFRESH: no token request
const authOk = { accessToken: "FAKE_MOJANG_ACCESS", clientToken: "FAKE_CLIENT_TOKEN", selectedProfile: { id: "fakeid", name: "FakePlayer" }, availableProfiles: [] };
const forbidden = (m) => ok({ error: "ForbiddenOperationException", errorMessage: m }, 403);

const S = (name, config, calls, responses = [], extra = {}) => ({ name, config, calls, responses, ...extra });
const FAKE_PW = "FAKE_PASSWORD";

const scenarios = [
  // ---- Mojang: add ----
  S("mojang add ok, trims username", baseCfg(), [["addMojangAccount", " fake@example.invalid ", FAKE_PW]], [ok(authOk)]),
  S("mojang add keeps an existing client token and sends it", db([moj("a")], "a", "FAKE_EXISTING_CLIENT"), [["addMojangAccount", "fake@example.invalid", FAKE_PW]], [ok(authOk)]),
  S("mojang add second account becomes selected", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["addMojangAccount", "b@example.invalid", FAKE_PW]], [ok({ ...authOk, selectedProfile: { id: "b", name: "Bee" } })]),
  S("mojang add without a profile (game not purchased)", baseCfg(), [["addMojangAccount", "u", FAKE_PW]], [ok({ ...authOk, selectedProfile: null })]),
  S("mojang add without selectedProfile key", baseCfg(), [["addMojangAccount", "u", FAKE_PW]], [ok({ accessToken: "FAKE" })]),
  S("mojang add 200 invalid json", baseCfg(), [["addMojangAccount", "u", FAKE_PW]], [ok("nope")]),
  S("mojang add connection refused", baseCfg(), [["addMojangAccount", "u", FAKE_PW]], [], { refused: true }),
  S("mojang add host not found", baseCfg(), [["addMojangAccount", "u", FAKE_PW]], [], { hostNotFound: true }),
  S("mojang add 500", baseCfg(), [["addMojangAccount", "u", FAKE_PW]], [ok("", 500)]),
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
    ["GoneException", {}, 410],
    ["SomethingElse", {}, 400],
  ].map(([error, rest, status]) => S(`mojang add error ${error} ${rest.cause || rest.errorMessage || ""}`.trim(), baseCfg(), [["addMojangAccount", "u", FAKE_PW]], [ok({ error, ...rest }, status)])),

  // ---- Mojang: remove ----
  S("mojang remove selected, falls back to the first account", db([moj("a"), moj("b")], "a", "FAKE_CLIENT_TOKEN"), [["removeMojangAccount", "a"]], [{ status: 204, body: "" }]),
  S("mojang remove an unselected account", db([moj("a"), moj("b")], "a", "FAKE_CLIENT_TOKEN"), [["removeMojangAccount", "b"]], [{ status: 204, body: "" }]),
  S("mojang remove the last account clears selection and client token", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["removeMojangAccount", "a"]], [{ status: 204, body: "" }]),
  S("mojang remove rejected by the server keeps the account", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["removeMojangAccount", "a"]], [forbidden("Invalid token.")]),
  S("mojang remove server error", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["removeMojangAccount", "a"]], [ok("", 500)]),
  S("mojang remove unreachable", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["removeMojangAccount", "a"]], [], { refused: true }),
  S("mojang remove unknown uuid", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["removeMojangAccount", "zzz"]]),

  // ---- Mojang: validate ----
  S("mojang validate ok (204)", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["validateSelected"]], [{ status: 204, body: "" }]),
  S("mojang validate 200 counts as invalid, refresh ok", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["validateSelected"]], [ok(""), ok({ accessToken: "FAKE_REFRESHED", clientToken: "FAKE_CLIENT_TOKEN" })]),
  S("mojang validate invalid (403), refresh ok updates the token", db([moj("a", { type: undefined })], "a", "FAKE_CLIENT_TOKEN"), [["validateSelected"]], [forbidden("Invalid token."), ok({ accessToken: "FAKE_REFRESHED", clientToken: "FAKE_CLIENT_TOKEN" })]),
  S("mojang validate invalid, refresh rejected", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["validateSelected"]], [forbidden("Invalid token."), forbidden("Invalid token.")]),
  S("mojang validate invalid, refresh unreachable-ish 500", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["validateSelected"]], [forbidden("Invalid token."), ok("", 500)]),
  S("mojang validate server error resolves undefined", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["validateSelected"]], [ok("", 500)]),
  S("mojang validate unreachable resolves undefined", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["validateSelected"]], [], { refused: true }),
  S("mojang validate refresh 200 empty body drops the token key", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["validateSelected"]], [forbidden("Invalid token."), ok("")]),
  S("validate with no selected account", baseCfg(), [["validateSelected"]]),
  S("validate with selectedAccount pointing nowhere", baseCfg({ selectedAccount: "ghost" }), [["validateSelected"]]),

  // ---- Microsoft: add ----
  S("microsoft add ok", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ...fullFlow]),
  S("microsoft add second account becomes selected", db([msa("a")], "a"), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ...fullFlow]),
  S("microsoft add, profile GET retried after a 500", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ok(xblOk), ok(xstsOk), ok(mcOk), ok("", 500), ok(profileOk)]),
  S("microsoft add, mc token without expires_in stores null expiry", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ok(xblOk), ok(xstsOk), ok({ ...mcOk, expires_in: undefined }), ok(profileOk)]),
  S("microsoft add, string expires_in coerces", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok({ ...tokenOk, expires_in: "100" }), ...fullFlow]),
  S("microsoft add token rejected (invalid_grant)", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok({ error: "invalid_grant" }, 400)]),
  S("microsoft add token 200 invalid json", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok("nope")]),
  S("microsoft add unreachable", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [], { refused: true }),
  S("microsoft add xbl 401 XErr", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), xerr(2148916233)]),
  S("microsoft add xbl 200 null body", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ok("null")]),
  S("microsoft add xsts no xbox account", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ok(xblOk), xerr(2148916233)]),
  S("microsoft add xsts banned country", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ok(xblOk), xerr(2148916235)]),
  S("microsoft add xsts under 18", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ok(xblOk), xerr(2148916238)]),
  S("microsoft add xsts unknown XErr", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ok(xblOk), xerr(2148916227)]),
  S("microsoft add mc token 401", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ok(xblOk), ok(xstsOk), ok({ error: "x" }, 401)]),
  S("microsoft add profile 404 (no profile)", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ok(xblOk), ok(xstsOk), ok(mcOk), ok({ error: "NOT_FOUND" }, 404)]),
  S("microsoft add profile 401", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ok(xblOk), ok(xstsOk), ok(mcOk), ok({ error: "x" }, 401)]),
  S("microsoft add profile 200 empty body throws a TypeError", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"]], [ok(tokenOk), ok(xblOk), ok(xstsOk), ok(mcOk), ok("")]),

  // ---- Microsoft: remove ----
  S("microsoft remove selected, falls back to the first account", db([msa("a"), msa("b")], "a"), [["removeMicrosoftAccount", "a"]]),
  S("microsoft remove the last account", db([msa("a")], "a", "FAKE_CLIENT_TOKEN"), [["removeMicrosoftAccount", "a"]]),
  S("microsoft remove unknown uuid still saves", db([msa("a")], "a"), [["removeMicrosoftAccount", "zzz"]]),

  // ---- Microsoft: validate ----
  S("microsoft validate, token still fresh: no requests", db([msa("a")], "a"), [["validateSelected"]]),
  S("microsoft validate, expiresAt missing counts as fresh", db([msa("a", { expiresAt: undefined })], "a"), [["validateSelected"]]),
  S("microsoft validate, expiresAt null counts as expired", db([msa("a", { expiresAt: null })], "a"), [["validateSelected"]], fullFlow),
  S("microsoft validate, expired exactly now refreshes", db([msa("a", { expiresAt: T })], "a"), [["validateSelected"]], fullFlow),
  S("microsoft validate, MC expired only: MC refresh reuses the MS token", db([msa("a", { expiresAt: T - 1 })], "a"), [["validateSelected"]], fullFlow),
  S("microsoft validate, both expired: full MS refresh", db([msa("a", { expiresAt: T - 1, microsoft: { expires_at: T - 1 } })], "a"), [["validateSelected"]], [ok(tokenOk), ...fullFlow]),
  S("microsoft validate, MS refresh token rejected", db([msa("a", { expiresAt: T - 1, microsoft: { expires_at: T - 1 } })], "a"), [["validateSelected"]], [ok({ error: "invalid_grant" }, 400)]),
  S("microsoft validate, MC refresh fails at xbl", db([msa("a", { expiresAt: T - 1 })], "a"), [["validateSelected"]], [xerr(2148916233)]),
  S("microsoft validate, MC refresh fails at the profile", db([msa("a", { expiresAt: T - 1 })], "a"), [["validateSelected"]], [ok(xblOk), ok(xstsOk), ok(mcOk), ok({ error: "x" }, 404)]),
  S("microsoft validate, unreachable", db([msa("a", { expiresAt: T - 1 })], "a"), [["validateSelected"]], [], { refused: true }),
  S("microsoft validate, microsoft block missing", db([{ ...msa("a", { expiresAt: T - 1 }), microsoft: undefined }], "a"), [["validateSelected"]], []),
  S("microsoft validate with two accounts only touches the selected one", db([msa("a"), msa("b", { expiresAt: T - 1 })], "b"), [["validateSelected"]], fullFlow),

  // ---- sequences ----
  S("add a microsoft account, then validate it", baseCfg(), [["addMicrosoftAccount", "FAKE_AUTH_CODE"], ["validateSelected"]], [ok(tokenOk), ...fullFlow]),
  S("add a mojang account, then validate it, then remove it", baseCfg(), [["addMojangAccount", "u@example.invalid", FAKE_PW], ["validateSelected"], ["removeMojangAccount", "fakeid"]], [ok(authOk), { status: 204, body: "" }, { status: 204, body: "" }]),
  S("failed add leaves the config as it was", db([moj("a")], "a", "FAKE_CLIENT_TOKEN"), [["addMojangAccount", "u", FAKE_PW], ["validateSelected"]], [forbidden("Invalid credentials."), { status: 204, body: "" }]),
];

const isDisplayable = (e) => e && typeof e === "object" && "title" in e && "desc" in e;
// The shape the renderer sees. A got/Node Error is recorded by class name: its message differs from Rust's.
const settle = async (p) => {
  try {
    const v = await p;
    return v === undefined ? { undef: true } : { resolved: v };
  } catch (e) {
    return isDisplayable(e) ? { rejected: { title: e.title, desc: e.desc } } : { rejectedError: e && e.constructor ? e.constructor.name : typeof e };
  }
};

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
  MojangRestAPI.authClient = got.extend({ prefixUrl: `${base}/auth`, responseType: "json", retry: 0 });

  fs.writeFileSync(CFG, j(sc.config, null, 4));
  for (const f of ["configmanager", "authmanager"]) delete require.cache[require.resolve(`${JS}/${f}`)];
  const ConfigManager = require(`${JS}/configmanager`);
  const AuthManager = require(`${JS}/authmanager`);
  ConfigManager.load();
  const results = [];
  for (const [fn, ...args] of sc.calls) {
    const quiet = console.log;
    console.log = () => {}; // the original prints the whole authenticate response, tokens included
    results.push(await settle(AuthManager[fn](...args)));
    console.log = quiet;
  }
  m.server.close();
  return { ...sc, config: JSON.parse(j(sc.config)), results, requests: m.seen, finalConfig: fs.readFileSync(CFG, "utf8") };
}

(async () => {
  require(`${JS}/langloader`).setupLanguage();
  const out = [];
  for (const sc of scenarios) {
    out.push(await run(sc));
    process.stderr.write(`recorded: ${sc.name}\n`);
  }
  fs.writeFileSync(OUT, j(out, null, 1) + "\n");
  process.stderr.write(`wrote ${out.length} scenarios to ${OUT}\n`);
  fs.rmSync(TMP, { recursive: true, force: true });
  process.exit(0);
})();
