// Caching GitHub releases proxy for RedLauncher: /gh/repos/<owner>/<repo>/releases/(latest|tags/<tag>).
// The token lives in the GITHUB_TOKEN secret, so all players share one 5000/h quota behind the cache.
const OWNER = "Redllamaaa";
const ALLOWED = new RegExp(`^/gh/repos/${OWNER}/[\\w.-]+/releases/(latest|tags/[^/]+)$`);

export default {
  async fetch(req, env, ctx) {
    const url = new URL(req.url);
    if (req.method !== "GET" || !ALLOWED.test(url.pathname)) return new Response("Not found", { status: 404 });
    const cache = caches.default;
    const hit = await cache.match(req.url);
    if (hit) return hit;
    const gh = await fetch("https://api.github.com" + url.pathname.slice(3), {
      headers: { "User-Agent": "RedLauncher-proxy", Accept: "application/vnd.github+json", Authorization: `Bearer ${env.GITHUB_TOKEN}` },
    });
    // cache successes for 5 min, 404s for 1 min; never cache 403/5xx so a limit hit recovers at once
    const ttl = gh.ok ? 300 : gh.status === 404 ? 60 : 0;
    const res = new Response(gh.body, { status: gh.status, headers: { "Content-Type": "application/json", "Cache-Control": `public, max-age=${ttl}` } });
    if (ttl) ctx.waitUntil(cache.put(req.url, res.clone()));
    return res;
  },
};
