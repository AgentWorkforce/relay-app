import assert from "node:assert/strict";
import { generateKeyPairSync, verify } from "node:crypto";
import { test } from "node:test";
import { appleError, assignBuild, scopedToken } from "./mobile-testflight-assign.mjs";

const bundleId = "com.agentworkforce.relayipad.alpha";
const app = { id: "app-1", type: "apps", attributes: { bundleId } };
const group = { id: "group-1", type: "betaGroups", attributes: { name: "Agent Relay Team", isInternalGroup: true, hasAccessToAllBuilds: false } };
function build(id, version = "77", state = "VALID", marketing = "version-1") {
  return { id, type: "builds", attributes: { version, processingState: state, expired: false },
    relationships: { preReleaseVersion: { data: { type: "preReleaseVersions", id: marketing } },
      buildBetaDetail: { data: { type: "buildBetaDetails", id: "details-1" } } } };
}
const related = [
  { type: "preReleaseVersions", id: "version-1", attributes: { version: "1.1" } },
  { type: "preReleaseVersions", id: "version-2", attributes: { version: "1.2" } },
  { type: "buildBetaDetails", id: "details-1", attributes: { internalBuildState: "READY_FOR_BETA_TESTING" } },
];

function stub(overrides = {}) {
  const calls = [];
  const members = new Set();
  const transport = { calls, members, tokenFor: (method, path) => `test-token:${method} ${path}`, sleep: async () => {},
    fetchImpl: async (input, options) => {
      const target = new URL(input);
      calls.push({ target, options });
      assert.equal(target.origin, "https://api.appstoreconnect.apple.com");
      assert.equal(options.redirect, "error");
      const key = `${options.method} ${target.pathname}`;
      if (key in overrides) return overrides[key](target, options, transport);
      if (key === "POST /v1/betaGroups/group-1/relationships/builds") {
        for (const item of JSON.parse(options.body).data) members.add(item.id);
        return { ok: true, status: 204, json: async () => { throw new Error("no body"); } };
      }
      const value = {
        "GET /v1/apps": { data: [app] },
        "GET /v1/betaGroups": { data: [group] },
        "GET /v1/betaGroups/group-1/relationships/builds": { data: [...members].map((id) => ({ type: "builds", id })) },
        "GET /v1/builds": { data: [build("build-77")], included: related },
      }[key];
      assert.ok(value, `unexpected request ${key}`);
      return { ok: true, status: 200, json: async () => value };
    } };
  return transport;
}

test("a VALID unassigned build is added to the internal group exactly once and verified", async () => {
  const transport = stub();
  const result = await assignBuild({ ...transport, bundleId, build: "77", version: "1.1" });
  assert.deepEqual(result, { bundleId, testerGroup: "Agent Relay Team", version: "1.1", build: "77",
    processingState: "VALID", internalBuildState: "READY_FOR_BETA_TESTING", assignment: "added" });
  const posts = transport.calls.filter(({ options }) => options.method === "POST");
  assert.equal(posts.length, 1);
  assert.equal(posts[0].target.pathname, "/v1/betaGroups/group-1/relationships/builds");
  assert.deepEqual(JSON.parse(posts[0].options.body), { data: [{ type: "builds", id: "build-77" }] });
  const groups = transport.calls.find(({ target }) => target.pathname === "/v1/betaGroups").target.searchParams;
  assert.equal(groups.get("filter[name]"), "Agent Relay Team");
  assert.equal(groups.get("filter[app]"), "app-1");
  const builds = transport.calls.find(({ target }) => target.pathname === "/v1/builds").target.searchParams;
  assert.equal(builds.get("filter[version]"), "77");
  assert.equal(builds.get("filter[preReleaseVersion.version]"), "1.1");
  assert.equal(JSON.stringify(result).includes("test-token"), false);
});

test("an already assigned build is left alone without any write", async () => {
  const transport = stub();
  transport.members.add("build-77");
  const result = await assignBuild({ ...transport, bundleId, build: "77" });
  assert.equal(result.assignment, "already assigned");
  assert.ok(transport.calls.every(({ options }) => options.method === "GET"));
});

test("processing is polled until VALID, including before Apple lists the upload", async () => {
  const states = [null, "PROCESSING", "PROCESSING", "VALID"];
  let slept = 0;
  const transport = stub({ "GET /v1/builds": async () => {
    const state = states.shift();
    const value = state ? { data: [build("build-77", "77", state)], included: related } : { data: [] };
    return { ok: true, status: 200, json: async () => value };
  } });
  const result = await assignBuild({ ...transport, bundleId, build: "77", version: "1.1", intervalMs: 10, sleep: async () => { slept += 1; } });
  assert.equal(result.assignment, "added");
  assert.equal(slept, 3);
});

test("FAILED or INVALID processing stops without assigning", async () => {
  for (const state of ["FAILED", "INVALID"]) {
    const transport = stub({ "GET /v1/builds": async () => ({ ok: true, status: 200,
      json: async () => ({ data: [build("build-77", "77", state)], included: related }) }) });
    await assert.rejects(assignBuild({ ...transport, bundleId, build: "77" }), new RegExp(state));
    assert.ok(transport.calls.every(({ options }) => options.method === "GET"));
  }
});

test("waiting gives up at the deadline without assigning", async () => {
  let clock = 0;
  const transport = stub({ "GET /v1/builds": async () => ({ ok: true, status: 200,
    json: async () => ({ data: [build("build-77", "77", "PROCESSING")], included: related }) }) });
  await assert.rejects(assignBuild({ ...transport, bundleId, build: "77", timeoutMs: 60000, intervalMs: 30000,
    now: () => clock, sleep: async (ms) => { clock += ms; } }), /not VALID within 1 minutes/);
  assert.ok(transport.calls.every(({ options }) => options.method === "GET"));
});

test("an ambiguous build number across app versions is refused unless the version is given", async () => {
  const both = async (target) => ({ ok: true, status: 200, json: async () => ({ included: related,
    data: [build("build-a", "77", "VALID", "version-1"), build("build-b", "77", "VALID", "version-2")]
      .filter((item) => !target.searchParams.get("filter[preReleaseVersion.version]") ||
        related.find((r) => r.id === item.relationships.preReleaseVersion.data.id).attributes.version === target.searchParams.get("filter[preReleaseVersion.version]")) }) });
  await assert.rejects(assignBuild({ ...stub({ "GET /v1/builds": both }), bundleId, build: "77" }), /More than one/);
  const transport = stub({ "GET /v1/builds": both });
  const result = await assignBuild({ ...transport, bundleId, build: "77", version: "1.2" });
  assert.equal(result.version, "1.2");
  assert.ok(transport.members.has("build-b"));
});

test("a missing, duplicated or external tester group is refused before any write", async () => {
  for (const data of [[], [group, { ...group, id: "group-2" }], [{ ...group, attributes: { ...group.attributes, isInternalGroup: false } }]]) {
    const transport = stub({ "GET /v1/betaGroups": async () => ({ ok: true, status: 200, json: async () => ({ data }) }) });
    await assert.rejects(assignBuild({ ...transport, bundleId, build: "77" }), /tester group|not an internal/);
    assert.ok(transport.calls.every(({ options }) => options.method === "GET"));
  }
});

test("an assignment Apple does not reflect is reported as a failure", async () => {
  const transport = stub({ "POST /v1/betaGroups/group-1/relationships/builds": async () => ({ ok: true, status: 204 }) });
  await assert.rejects(assignBuild({ ...transport, bundleId, build: "77" }), /does not list build/);
});

test("unsupported apps and malformed build inputs fail before any network call", async () => {
  for (const input of [{ bundleId: "example.unrelated", build: "77" }, { bundleId, build: "77; rm" }, { bundleId, build: "" },
    { bundleId, build: undefined }, { bundleId, build: "77", version: "1.1&x=y" }]) {
    let touched = false;
    await assert.rejects(assignBuild({ ...input, tokenFor: () => { touched = true; }, fetchImpl: async () => { touched = true; } }));
    assert.equal(touched, false);
  }
});

test("pagination cannot redirect credentials off Apple or into another endpoint", async () => {
  for (const next of ["https://untrusted.test/v1/apps", "/v1/betaTesters", "/v1/apps?loop=1#fragment"]) {
    const transport = stub({ "GET /v1/apps": async () => ({ ok: true, status: 200, json: async () => ({ data: [app], links: { next } }) }) });
    await assert.rejects(assignBuild({ ...transport, bundleId, build: "77" }), /unsafe/);
    assert.equal(transport.calls.length, 1);
  }
});

test("API errors and transport errors never expose credentials or group identifiers", async () => {
  await assert.rejects(assignBuild({ bundleId, build: "77", tokenFor: () => "secret", fetchImpl: async () => { throw new Error("Authorization: secret"); } }),
    (error) => error.message === "App Store Connect could not be reached.");
  const transport = stub({ "POST /v1/betaGroups/group-1/relationships/builds": async () => ({ ok: false, status: 409, json: async () => ({ error: "secret" }) }) });
  await assert.rejects(assignBuild({ ...transport, bundleId, build: "77" }),
    (error) => error.message === "App Store Connect returned HTTP 409 for POST /v1/betaGroups/{id}/relationships/builds." );
});

test("reads are scoped to their request; the one membership POST is unscoped but still expires in five minutes", () => {
  const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
  const credentials = { key: privateKey, keyId: "key-id", issuer: "issuer" };
  const token = scopedToken(credentials, "POST", "/v1/betaGroups/group-1/relationships/builds", 1000);
  const [header, payload, signature] = token.split(".");
  // Apple answered HTTP 405 to this POST when the JWT carried a scope claim.
  assert.deepEqual(JSON.parse(Buffer.from(payload, "base64url")), { iss: "issuer", iat: 1000, exp: 1300, aud: "appstoreconnect-v1" });
  assert.deepEqual(JSON.parse(Buffer.from(header, "base64url")), { alg: "ES256", kid: "key-id", typ: "JWT" });
  assert.ok(verify("sha256", Buffer.from(`${header}.${payload}`), { key: publicKey, dsaEncoding: "ieee-p1363" }, Buffer.from(signature, "base64url")));
  assert.match(JSON.parse(Buffer.from(scopedToken(credentials, "GET", "/v1/builds?filter%5Bversion%5D=77", 1000).split(".")[1], "base64url")).scope[0],
    /^GET \/v1\/builds\?filter%5Bversion%5D=77$/);
  for (const [method, path] of [["POST", "/v1/builds"], ["PATCH", "/v1/betaGroups/group-1"], ["DELETE", "/v1/betaGroups/group-1/relationships/builds"],
    ["GET", "/v1/betaTesters"], ["POST", "/v1/betaGroups/group-1/relationships/betaTesters"], ["POST", "/v1/betaGroups/group-1/relationships/builds?x=1"]]) {
    assert.throws(() => scopedToken(credentials, method, path), /Unsupported/);
  }
});

test("each request is signed for its exact method, path and query", async () => {
  const { privateKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
  const transport = stub();
  const underlying = transport.fetchImpl;
  transport.tokenFor = (method, path) => scopedToken({ key: privateKey, keyId: "test", issuer: "test" }, method, path);
  transport.fetchImpl = async (input, options) => {
    const target = new URL(input);
    const claims = JSON.parse(Buffer.from(options.headers.Authorization.slice("Bearer ".length).split(".")[1], "base64url"));
    if (options.method === "GET") assert.deepEqual(claims.scope, [`GET ${target.pathname}${target.search}`]);
    else assert.equal("scope" in claims, false);
    assert.equal(claims.exp - claims.iat, 300);
    return underlying(input, options, transport);
  };
  await assignBuild({ ...transport, bundleId, build: "77" });
  assert.equal(transport.calls.filter(({ options }) => options.method === "POST").length, 1);
});

test("a rejected POST reports Apple's error code and title, never the detail or credentials", async () => {
  const transport = stub({ "POST /v1/betaGroups/group-1/relationships/builds": async () => ({ ok: false, status: 405,
    json: async () => ({ errors: [{ status: "405", code: "METHOD_NOT_ALLOWED",
      title: "The request method is not valid for the resource path.",
      detail: "secret group-1 Authorization: Bearer test-token" }] }) }) });
  await assert.rejects(assignBuild({ ...transport, bundleId, build: "77" }), (error) => {
    assert.equal(error.message, "App Store Connect returned HTTP 405 for POST /v1/betaGroups/{id}/relationships/builds." +
      " Apple error: METHOD_NOT_ALLOWED: The request method is not valid for the resource path.");
    return true;
  });
});

test("Apple error text is filtered to plain text, truncated and optional", async () => {
  const body = (value) => ({ json: async () => value });
  assert.equal(await appleError(body({ errors: [{ code: "FORBIDDEN_ERROR", title: "Forbidden\n::error::x <b>`$(id)`" }] })),
    " Apple error: FORBIDDEN_ERROR: Forbiddenerrorx b(id).");
  assert.equal((await appleError(body({ errors: [{ code: "C".repeat(200), title: "T".repeat(500) }] }))).length,
    " Apple error: ".length + 64 + 2 + 160 + 1);
  assert.equal(await appleError(body({ errors: [{ title: "Only a title" }] })), " Apple error: Only a title.");
  for (const value of [{}, { errors: [] }, { errors: [{ detail: "secret" }] }, { error: "secret" }, null]) {
    assert.equal(await appleError(body(value)), "");
  }
  assert.equal(await appleError({ json: async () => { throw new Error("not JSON"); } }), "");
});
