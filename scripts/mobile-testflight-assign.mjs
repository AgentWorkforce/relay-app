// Adds one uploaded TestFlight build to its app's internal tester group.
//
// Internal groups created with hasAccessToAllBuilds=false receive only the
// builds added to them, and App Store Connect cannot change that setting after
// a group is created (BetaGroupUpdateRequest has no hasAccessToAllBuilds). So
// every internal upload is added explicitly. The one write this script can
// make is POST /v1/betaGroups/{id}/relationships/builds for that build.
// Credentials and JWTs never leave memory except for an Authorization header
// sent to Apple's fixed API host.
//
// Reads use JWTs scoped to their exact request. Apple rejected a scoped JWT
// for the membership POST with HTTP 405 (Alpha 1.1 (79), run 50867379640), so
// that one POST is signed without a scope claim. It still expires in five
// minutes, and this script refuses to sign any other write.
import { createPrivateKey, sign } from "node:crypto";
import { appendFile } from "node:fs/promises";
import { setTimeout as delay } from "node:timers/promises";
import { pathToFileURL } from "node:url";

const ORIGIN = "https://api.appstoreconnect.apple.com";
const TARGETS = new Map([
  ["com.agentworkforce.relayipad", "Internal Devices"],
  ["com.agentworkforce.relayipad.alpha", "Agent Relay Team"],
]);
const MAX_PAGES = 50;
const ID = /^[A-Za-z0-9_-]{1,128}$/;
const BUILD_NUMBER = /^[0-9]{1,9}(\.[0-9]{1,9}){0,2}$/;
const MEMBERSHIP = /^\/v1\/betaGroups\/[A-Za-z0-9_-]{1,128}\/relationships\/builds$/;
export class AssignError extends Error {}

function allowed(method, path) {
  if (method === "GET") return ["/v1/apps", "/v1/betaGroups", "/v1/builds"].includes(path) || MEMBERSHIP.test(path);
  return method === "POST" && MEMBERSHIP.test(path);
}

export function scopedToken(credentials, method, path, now = Math.floor(Date.now() / 1000)) {
  const target = new URL(path, ORIGIN);
  if (target.origin !== ORIGIN || target.username || target.password || target.hash || !allowed(method, target.pathname) ||
      (method === "POST" && target.search)) {
    throw new AssignError("Unsupported App Store Connect request.");
  }
  const encode = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const header = encode({ alg: "ES256", kid: credentials.keyId, typ: "JWT" });
  const claims = { iss: credentials.issuer, iat: now, exp: now + 300, aud: "appstoreconnect-v1" };
  if (method === "GET") claims.scope = [`GET ${target.pathname}${target.search}`];
  const payload = encode(claims);
  const unsigned = `${header}.${payload}`;
  const signature = sign("sha256", Buffer.from(unsigned), {
    key: credentials.key, dsaEncoding: "ieee-p1363",
  }).toString("base64url");
  return `${unsigned}.${signature}`;
}

// Apple's error code and title are fixed descriptions such as
// "FORBIDDEN_ERROR" and "This request is forbidden for security reasons".
// Only those two fields are reported, filtered to plain text and truncated.
// The detail field and anything else in the body are dropped.
export async function appleError(response) {
  let value;
  try { value = await response.json(); } catch { return ""; }
  const first = Array.isArray(value?.errors) ? value.errors[0] : undefined;
  const clean = (text, allowed, max) => typeof text === "string"
    ? text.replace(allowed, "").slice(0, max).replace(/[\s.]+$/, "").trim() : "";
  const code = clean(first?.code, /[^A-Za-z0-9_]/g, 64);
  const title = clean(first?.title, /[^A-Za-z0-9 _.,'()-]/g, 160);
  return code || title ? ` Apple error: ${[code, title].filter(Boolean).join(": ")}.` : "";
}

function url(path, query = {}) {
  const result = new URL(path, ORIGIN);
  result.search = new URLSearchParams(query).toString();
  return result.href;
}

export async function assignBuild({
  fetchImpl = fetch, tokenFor, bundleId, build, version = "",
  timeoutMs = 45 * 60 * 1000, intervalMs = 30 * 1000, sleep = delay, now = Date.now, log = () => {},
}) {
  const groupName = TARGETS.get(bundleId);
  if (!groupName) throw new AssignError("Unsupported mobile app.");
  if (typeof build !== "string" || !BUILD_NUMBER.test(build)) throw new AssignError("The build number must be digits such as 77.");
  if (version && !/^[0-9]{1,9}(\.[0-9]{1,9}){0,2}$/.test(version)) throw new AssignError("The app version must be digits such as 1.1.");

  async function request(method, href, body) {
    const target = new URL(href, ORIGIN);
    if (target.origin !== ORIGIN || target.username || target.password || target.hash || !allowed(method, target.pathname)) {
      throw new AssignError("Refused an unsafe App Store Connect request.");
    }
    let response;
    try {
      response = await fetchImpl(target.href, { method, redirect: "error",
        headers: { Authorization: `Bearer ${tokenFor(method, `${target.pathname}${target.search}`)}`, Accept: "application/json",
          ...(body ? { "Content-Type": "application/json" } : {}) },
        ...(body ? { body: JSON.stringify(body) } : {}),
        signal: AbortSignal.timeout(30000) });
    } catch { throw new AssignError("App Store Connect could not be reached."); }
    if (!response.ok) {
      throw new AssignError(`App Store Connect returned HTTP ${response.status} for ${method} ${target.pathname.replace(/\/betaGroups\/[^/]+/, "/betaGroups/{id}")}.${await appleError(response)}`);
    }
    return response;
  }

  async function pages(first) {
    const path = new URL(first).pathname;
    let next = first;
    const visited = new Set();
    const data = [];
    const included = [];
    while (next) {
      const target = new URL(next, ORIGIN);
      if (target.origin !== ORIGIN || target.pathname !== path || visited.has(target.href) || visited.size >= MAX_PAGES) {
        throw new AssignError("Refused unsafe or excessive App Store Connect pagination.");
      }
      visited.add(target.href);
      const response = await request("GET", target.href);
      let value;
      try { value = await response.json(); }
      catch { throw new AssignError("App Store Connect returned an unreadable response."); }
      if (!Array.isArray(value.data)) throw new AssignError("App Store Connect returned an incomplete response.");
      data.push(...value.data);
      included.push(...(Array.isArray(value.included) ? value.included : []));
      next = value.links?.next;
      if (next != null && typeof next !== "string") throw new AssignError("App Store Connect returned invalid pagination.");
    }
    return { data, included };
  }

  const apps = await pages(url("/v1/apps", { "filter[bundleId]": bundleId, "fields[apps]": "bundleId", limit: "200" }));
  const matchingApps = apps.data.filter((app) => app.attributes?.bundleId === bundleId);
  if (matchingApps.length !== 1 || !ID.test(matchingApps[0].id)) throw new AssignError("The exact mobile app could not be identified uniquely.");
  const app = matchingApps[0].id;

  const groups = await pages(url("/v1/betaGroups", { "filter[app]": app, "filter[name]": groupName,
    "fields[betaGroups]": "name,isInternalGroup,hasAccessToAllBuilds", limit: "200" }));
  const matchingGroups = groups.data.filter((group) => group.attributes?.name === groupName);
  if (matchingGroups.length !== 1 || !ID.test(matchingGroups[0].id)) throw new AssignError(`The "${groupName}" tester group could not be identified uniquely.`);
  const group = matchingGroups[0];
  if (group.attributes?.isInternalGroup !== true) throw new AssignError(`"${groupName}" is not an internal tester group; refusing to distribute to it.`);

  const buildQuery = { "filter[app]": app, "filter[version]": build, "filter[expired]": "false", limit: "200",
    include: "preReleaseVersion,buildBetaDetail",
    "fields[builds]": "version,processingState,expired,preReleaseVersion,buildBetaDetail",
    "fields[preReleaseVersions]": "version", "fields[buildBetaDetails]": "internalBuildState" };
  if (version) buildQuery["filter[preReleaseVersion.version]"] = version;
  const label = `${version || "?"} (${build})`;
  const deadline = now() + timeoutMs;
  let found;
  for (;;) {
    const builds = await pages(url("/v1/builds", buildQuery));
    const related = new Map(builds.included.map((item) => [`${item.type}:${item.id}`, item.attributes ?? {}]));
    const relation = (item, name) => {
      const ref = item.relationships?.[name]?.data;
      return related.get(`${ref?.type}:${ref?.id}`) ?? {};
    };
    const matches = builds.data.filter((item) => item.attributes?.version === build &&
      (!version || relation(item, "preReleaseVersion").version === version));
    if (matches.length > 1) throw new AssignError(`More than one unexpired build ${label} exists; pass the app version too.`);
    if (matches.length === 1) {
      const item = matches[0];
      if (!ID.test(item.id)) throw new AssignError("Apple returned an invalid build identifier.");
      const state = item.attributes?.processingState;
      if (state === "FAILED" || state === "INVALID") throw new AssignError(`Build ${label} finished processing as ${state}; it cannot be tested.`);
      if (state === "VALID") {
        found = { id: item.id, version: relation(item, "preReleaseVersion").version ?? version,
          internalBuildState: relation(item, "buildBetaDetail").internalBuildState };
        break;
      }
      log(`Build ${label} is ${typeof state === "string" ? state : "not yet reported"}; waiting.`);
    } else {
      log(`Build ${label} is not listed by App Store Connect yet; waiting.`);
    }
    if (now() + intervalMs > deadline) throw new AssignError(`Build ${label} was not VALID within ${Math.round(timeoutMs / 60000)} minutes.`);
    await sleep(intervalMs);
  }

  const membershipUrl = url(`/v1/betaGroups/${group.id}/relationships/builds`, { limit: "200" });
  const isMember = async () => (await pages(membershipUrl)).data.some((item) => item.type === "builds" && item.id === found.id);
  let assignment = "already assigned";
  if (!(await isMember())) {
    await request("POST", url(`/v1/betaGroups/${group.id}/relationships/builds`), { data: [{ type: "builds", id: found.id }] });
    if (!(await isMember())) throw new AssignError(`Apple accepted the assignment but "${groupName}" does not list build ${label}.`);
    assignment = "added";
  }
  const state = (value) => typeof value === "string" && /^[A-Z_]{1,64}$/.test(value) ? value : "UNKNOWN";
  return {
    bundleId, testerGroup: groupName,
    version: typeof found.version === "string" && /^[0-9.]{1,32}$/.test(found.version) ? found.version : "unknown",
    build, processingState: "VALID", internalBuildState: state(found.internalBuildState), assignment,
  };
}

async function main() {
  const names = ["APPLE_MOBILE_API_KEY_BASE64", "APPLE_MOBILE_API_KEY_ID", "APPLE_MOBILE_API_ISSUER"];
  if (names.some((name) => !process.env[name])) throw new AssignError("Required App Store Connect credentials are unavailable.");
  let key;
  try { key = createPrivateKey(Buffer.from(process.env.APPLE_MOBILE_API_KEY_BASE64, "base64")); }
  catch { throw new AssignError("The App Store Connect signing key could not be loaded."); }
  const credentials = { key, keyId: process.env.APPLE_MOBILE_API_KEY_ID, issuer: process.env.APPLE_MOBILE_API_ISSUER };
  const result = await assignBuild({
    bundleId: process.env.MOBILE_BUNDLE_ID, build: process.env.MOBILE_BUILD_NUMBER, version: process.env.MOBILE_APP_VERSION || "",
    tokenFor: (method, path) => scopedToken(credentials, method, path),
    log: (line) => process.stdout.write(`${line}\n`),
  });
  const report = JSON.stringify(result, null, 2);
  process.stdout.write(`${report}\n`);
  if (result.internalBuildState === "MISSING_EXPORT_COMPLIANCE") {
    process.stdout.write("::warning::The build is assigned but still needs export compliance answers before testers can install it.\n");
  }
  if (process.env.GITHUB_STEP_SUMMARY) await appendFile(process.env.GITHUB_STEP_SUMMARY, `## TestFlight tester group\n\n\`\`\`json\n${report}\n\`\`\`\n`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((error) => {
    // All operational errors above are fixed, credential-free descriptions.
    process.stderr.write(`${error instanceof AssignError ? error.message : "TestFlight assignment failed without exposing request details."}\n`);
    process.exitCode = 1;
  });
}
