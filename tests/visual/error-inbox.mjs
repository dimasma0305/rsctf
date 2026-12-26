// Browser-only fixtures: all API reads/writes are intercepted; no production calls.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { launchBrowser, isRetiredInterception } from "./cdp.mjs";
import { serveAccountBuild } from "./account-access-fixtures.mjs";
import { fixture } from "./full-layout-fixtures.mjs";
import { repositoryRoot } from "./route-catalog.mjs";

const output = resolve(repositoryRoot, "visual-audit-output/error-inbox");
mkdirSync(output, { recursive: true });
// A banner added after hashing used to give two different scripts the
// same immutable URL. Cover the real bundle, including workers and PDFs.
const staticDir = resolve(repositoryRoot, "web/build/static");
const traceIndex = JSON.parse(readFileSync(resolve(repositoryRoot, "web/.rsctf-ui-traces.json"), "utf8"));
assert.equal(
  readdirSync(resolve(repositoryRoot, "web/build"), { recursive: true })
    .some((file) => file.endsWith(".map") || file.endsWith(".rsctf-ui-traces.json")),
  false,
  "public frontend must contain neither source maps nor the private index",
);
let mappedFrame;
let bannerFiles = 0;
for (const file of readdirSync(staticDir)) {
  if (!/\.(?:[mc]?js|css)$/.test(file)) continue;
  const body = readFileSync(resolve(staticDir, file), "utf8");
  if (!body.startsWith("/* RS::CTF Web @")) continue;
  const banner = body.slice(0, body.indexOf("*/") + 2);
  const hash = createHash("sha256").update(banner).digest("hex").slice(0, 16);
  assert.ok(file.split(".").includes(hash), `Missing banner identity in ${file}`);
  const assetId = createHash("sha256").update("/static/" + file).digest("hex").slice(0, 32);
  const range = traceIndex.assets[assetId]?.find((row) => row[6] > 0);
  if (!mappedFrame && range) {
    const [line, column, end] = range;
    assert.ok(line > banner.split("\n").length);
    assert.ok(end - 1 <= body.split(/\r\n?|\n|\u2028|\u2029/)[line - 1].length);
    mappedFrame = { file, line, column, assetId };
  }
  bannerFiles++;
}
assert.ok(bannerFiles > 0, "Expected versioned assets in the production build");
assert.ok(mappedFrame, "Expected a first-party component in the private release index");
const server = await serveAccountBuild(resolve(repositoryRoot, "web/build"));
const browser = await launchBrowser();
const { cdp } = browser;
const id = "018f47d2-0c9a-4b31-8d1f-a1976639466f",
  reference = `ERR-${id}`;
const issue = {
  id,
  source: "Browser",
  code: "ReactFailure",
  route: "/games/{id}/*",
  location: "browser:120:7",
  status: "New",
  firstSeen: Date.now(),
  lastSeen: Date.now(),
  occurrences: 4,
  affectedSessions: 2,
  firstRelease: "0.1.208",
  lastRelease: "0.1.208",
};
const errors = [],
  writes = [],
  reports = [];
const feedbackRecords = [];
const pending = new Set();
let empty = false,
  detailBuild = "a".repeat(40),
  unavailable = false;
const evaluate = async (expression) => {
  const r = await cdp.send("Runtime.evaluate", {
    expression,
    awaitPromise: true,
    returnByValue: true,
  });
  if (r.exceptionDetails)
    throw new Error(
      r.exceptionDetails.exception?.description || r.exceptionDetails.text,
    );
  return r.result?.value;
};
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const wait = async (expression) => {
  for (let n = 0; n < 100; n++) {
    if (await evaluate(`Boolean(document.body && (${expression}))`)) return;
    await pause(100);
  }
  throw new Error(`Timed out: ${expression}`);
};
const waitWrites = async (count) => {
  for (let n = 0; n < 100; n++) {
    if (writes.length >= count) return;
    await pause(100);
  }
  throw new Error(`Timed out waiting for ${count} diagnostic writes`);
};
const click = async (label) => {
  const q = `Array.from(document.querySelectorAll('button')).find(b=>b.textContent.trim()===${JSON.stringify(label)}&&b.getBoundingClientRect().height>0)`;
  await wait(q);
  await evaluate(`${q}.focus();${q}.click()`);
};
const audit = async (name) => {
  await pause(350);
  await evaluate(
    readFileSync(
      resolve(repositoryRoot, "web/node_modules/axe-core/axe.min.js"),
      "utf8",
    ),
  );
  const result = await evaluate(
    `axe.run(document,{runOnly:{type:'tag',values:['wcag2a','wcag2aa','wcag21aa']}}).then(r=>r.violations.map(v=>({id:v.id,nodes:v.nodes.map(n=>n.target)})))`,
  );
  assert.deepEqual(result, [], name + " accessibility");
  assert.equal(
    await evaluate("document.documentElement.scrollWidth<=innerWidth+1"),
    true,
    name + " overflow",
  );
  const screenshot = await cdp.send("Page.captureScreenshot", {
    format: "png",
    captureBeyondViewport: true,
  });
  writeFileSync(
    resolve(output, `${name}.png`),
    Buffer.from(screenshot.data, "base64"),
  );
  reports.push({ name, axe: result, overflow: false });
};
cdp.on("Fetch.requestPaused", (event) => {
  const task = (async () => {
    const url = new URL(event.request.url);
    if (!url.pathname.startsWith("/api/") && !url.pathname.startsWith("/hub/"))
      return cdp.send("Fetch.continueRequest", { requestId: event.requestId });
    let response;
    if (url.pathname === "/api/admin/runtime/docker-bridge")
      response = { body: { warning: true } };
    else if (url.pathname === "/api/admin/errors")
      response = { body: empty ? [] : [issue] };
    else if (url.pathname === `/api/admin/errors/${id}`) {
      if (event.request.method === "PATCH") {
        const input = JSON.parse(event.request.postData);
        issue.status = input.status;
        writes.push({ path: url.pathname, input });
        response = { status: 204 };
      } else
        response = {
          body: {
            occurrences: [
              {
                id,
                seen: Date.now(),
                release: "0.1.208",
                gitSha: detailBuild,
                trace: {
                  method: "POST",
                  httpStatus: 503,
                  elapsedMs: 240,
                  retryAfterSeconds: 5,
                  cause: "Runtime",
                  site: "1234567890abcdef-42-8",
                },
                context: {
                  gameId: 58,
                  challengeId: 953,
                  operationId: id,
                  lifecyclePhase: "NetworkAttach",
                  browser: "Firefox",
                  documentRelease: "Previous", assetKind: "script", sameOrigin: true, hashedStaticAsset: true,
                  os: "Linux",
                  frames: detailBuild.startsWith("a") ? [
                    { line: 120, column: 7 },
                    { line: 34, column: 98, source: {
                      file: "web/src/pages/admin/games/[id]/Info.tsx", line: 42, column: 12, component: "GameInfo",
                    } },
                  ] : [{ line: 120, column: 7 }],
                },
              },
            ],
            feedback: feedbackRecords,
            trend: [
              { hour: Math.floor(Date.now() / 3600000) * 3600000, count: 4 },
            ],
          },
        };
    } else if (url.pathname === "/api/errors/report") {
      const input = JSON.parse(event.request.postData);
      writes.push({ path: url.pathname, input });
      assert.equal(JSON.stringify(input).includes("do-not-send"), false);
      assert.deepEqual(
        Object.keys(input).filter(
          (key) =>
            ![
              "code",
              "route",
              "browser",
              "os",
              "frames",
              "release",
              "gitSha",
              "assetKind", "sameOrigin", "hashedStaticAsset", "extensionOrigin", "documentBeforeRelease",
            ].includes(key),
        ),
        [],
      );
      response = unavailable
        ? { status: 503, body: { title: "unavailable" } }
        : { status: 202, body: { accepted: true, reference } };
    } else if (url.pathname === "/api/errors/feedback") {
      const input = JSON.parse(event.request.postData);
      writes.push({
        path: url.pathname,
        input,
      });
      feedbackRecords.push({
        reference: input.reference,
        seen: Date.now(),
        trying: input.trying,
        expected: input.expected,
      });
      response = { status: 204 };
    } else
      response = fixture(
        url.pathname + url.search,
        event.request.method,
        "Admin",
      );
    if (response.status === 404) errors.push(`Unknown fixture ${url.pathname}`);
    await cdp.send("Fetch.fulfillRequest", {
      requestId: event.requestId,
      responseCode: response.status ?? 200,
      responseHeaders: [{ name: "content-type", value: "application/json" }],
      body: Buffer.from(
        response.status === 204 ? "" : JSON.stringify(response.body),
      ).toString("base64"),
    });
  })().catch((error) => {
    if (!isRetiredInterception(error)) errors.push(String(error));
  });
  pending.add(task);
  task.finally(() => pending.delete(task));
});
try {
  cdp.on("Runtime.exceptionThrown", ({ exceptionDetails }) =>
    errors.push(
      exceptionDetails.exception?.description || exceptionDetails.text,
    ),
  );
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  await cdp.send("Fetch.enable", { patterns: [{ urlPattern: "*" }] });
  for (const width of [1440, 320]) {
    issue.status = "New";
    detailBuild = "a".repeat(40);
    feedbackRecords.length = 0;
    empty = false;
    await cdp.send("Emulation.setDeviceMetricsOverride", {
      width,
      height: 900,
      deviceScaleFactor: 1,
      mobile: false,
    });
    await cdp.send("Page.navigate", { url: server.origin + "/admin/dashboard" });
    await wait('document.body.innerText.includes("Container runtime bridge unavailable")');
    await audit(`runtime-warning-${width}`);
    await cdp.send("Page.navigate", { url: server.origin + "/admin/errors" });
    await wait('document.body.innerText.includes("4 occurrences")');
    await audit(`inbox-${width}`);
    await click("View issue");
    await wait('document.querySelector("[role=dialog]")');
    await wait('document.body.innerText.includes("Phase: NetworkAttach") && document.body.innerText.includes("Challenge #953")');
    await wait('document.body.innerText.includes("POST 503") && document.body.innerText.includes("240 ms")');
    await wait('document.body.innerText.includes("1234567890abcdef-42-8") && document.body.innerText.includes("Copy trace")');
    await evaluate('Array.from(document.querySelectorAll("[role=dialog] button")).find(b=>b.textContent.trim()==="Copy trace").focus()');
    assert.equal(await evaluate('document.activeElement?.textContent.trim()'), "Copy trace");
    await wait('document.body.innerText.includes("hashed static asset") && document.body.innerText.includes("Page from an older release")');
    await wait('document.body.innerText.includes("GameInfo") && document.body.innerText.includes("web/src/pages/admin/games/[id]/Info.tsx:42:12")');
    await cdp.send("Page.bringToFront");
    await evaluate('document.querySelector("[role=dialog] summary").focus()');
    assert.equal(await evaluate('document.activeElement.matches("[role=dialog] summary")'), true);
    for (const type of ["keyDown", "keyUp"]) {
      await cdp.send("Input.dispatchKeyEvent", {
        type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13,
        ...(type === "keyDown" ? { text: "\r" } : {}),
      });
    }
    await wait('document.querySelector("[role=dialog] details[open]")?.innerText.includes("120:7")');
    await audit(`source-trace-${width}`);
    // A fast close/reopen must fetch current detail even inside SWR's
    // default deduplication window. Keep the issue identity unchanged.
    await evaluate('document.querySelector("[role=dialog] button[aria-label=Close]").click()');
    await wait('!document.querySelector("[role=dialog]")');
    detailBuild = "b".repeat(40);
    await click("View issue");
    await wait('document.querySelector("[role=dialog]")?.innerText.includes("b".repeat(40))');
    await wait('document.body.innerText.includes("No matching source location") && !document.body.innerText.includes("GameInfo")');
    await audit(`detail-${width}`);
    await evaluate(
      'document.querySelector("[role=dialog] [role=combobox]").focus();document.querySelector("[role=dialog] [role=combobox]").click()',
    );
    await wait(
      'Array.from(document.querySelectorAll("[role=option]")).some(x=>x.textContent==="Resolved"&&x.getBoundingClientRect().height>0)',
    );
    await pause(250);
    const position = await evaluate(
      '(() => {const r=Array.from(document.querySelectorAll("[role=option]")).find(x=>x.textContent==="Resolved"&&x.getBoundingClientRect().height>0).getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()',
    );
    await cdp.send("Input.dispatchMouseEvent", {
      type: "mousePressed",
      button: "left",
      clickCount: 1,
      ...position,
    });
    await cdp.send("Input.dispatchMouseEvent", {
      type: "mouseReleased",
      button: "left",
      clickCount: 1,
      ...position,
    });
    await wait('!document.querySelector("[role=dialog]")');
    assert.equal(issue.status, "Resolved");
    await evaluate(
      `(() => {
        const error = new Error('flag{do-not-send} https://private.invalid/?token=do-not-send')
        error.stack = 'Error: do-not-send\\n at privateFn (' + location.origin + '/static/${mappedFrame.file}?token=do-not-send:${mappedFrame.line}:${mappedFrame.column})'
        window.dispatchEvent(new ErrorEvent('error',{error}))
      })()`,
    );
    await wait(
      `document.body.innerText.includes("This error was automatically reported")`,
    );
    assert.equal(
      writes.filter((write) => write.path === "/api/errors/report").length,
      width === 1440 ? 1 : 2,
    );
    assert.deepEqual(writes.at(-1).input.frames, [
      { line: mappedFrame.line, column: mappedFrame.column, assetId: mappedFrame.assetId },
    ]);
    const beforeDetails = writes.length;
    if (width === 320) {
      await evaluate(
        'Array.from(document.querySelectorAll("button")).find(b=>b.textContent.trim()==="Add more details").focus()',
      );
      await wait(
        'document.activeElement?.textContent.trim()==="Add more details"',
      );
      await cdp.send("Page.bringToFront");
      await cdp.send("Input.dispatchKeyEvent", {
        type: "keyDown",
        key: " ",
        code: "Space",
        windowsVirtualKeyCode: 32,
      });
      await cdp.send("Input.dispatchKeyEvent", {
        type: "keyUp",
        key: " ",
        code: "Space",
        windowsVirtualKeyCode: 32,
      });
    } else await click("Add more details");
    await wait('document.querySelector("[role=dialog] textarea")');
    assert.equal(
      writes.length,
      beforeDetails,
      "opening details does not resend the error",
    );
    assert.equal(
      await evaluate(
        'document.querySelector("[role=dialog]").contains(document.activeElement)',
      ),
      true,
    );
    await audit(`feedback-${width}`);
    await evaluate('document.querySelector("[role=dialog] textarea").focus()');
    await cdp.send("Input.insertText", {
      text: "I opened the challenge card.",
    });
    await click("Send details");
    await wait('document.body.innerText.includes("Details added")');
    assert.equal(writes.at(-1).input.reference, id);
    assert.equal(writes.at(-1).input.contact, false);
    assert.equal(
      writes.filter((write) => write.path === "/api/errors/report").length,
      width === 1440 ? 1 : 2,
    );
    await click("Close");
    await wait('!document.querySelector("[role=dialog]")');
    if (width === 320)
      assert.equal(
        await evaluate("document.activeElement?.textContent.trim()"),
        "Add more details",
      );
    await click("View issue");
    await wait(
      'document.querySelector("[role=dialog]")?.innerText.includes("I opened the challenge card")',
    );
    await audit(`feedback-in-issue-${width}`);
    await evaluate(
      'document.querySelector("[role=dialog] button[aria-label=Close]").click()',
    );
    await wait('!document.querySelector("[role=dialog]")');
  }
  for (const width of [1440, 320]) {
    await cdp.send("Emulation.setDeviceMetricsOverride", {width, height: 768, deviceScaleFactor: 1, mobile: width === 320});
    const count = writes.length;
    await evaluate(`(() => {
      const url = location.origin + '/static/test${width === 320 ? "0320" : "1440"}.js?token=do-not-send'
      const input = document.createElement('textarea')
      input.id = 'unsaved'
      input.value = 'do-not-send'
      document.body.append(input)
      const link = document.createElement('link')
      link.rel = 'modulepreload'
      link.href = url
      document.body.append(link)
      link.dispatchEvent(new Event('error'))
      const failure = new TypeError('Failed to fetch dynamically imported module: ' + url)
      window.dispatchEvent(Object.assign(new Event('vite:preloadError'), {payload:failure}))
      window.dispatchEvent(new PromiseRejectionEvent('unhandledrejection',{promise:Promise.resolve(),reason:failure}))
      const image = document.createElement('img')
      image.src = '/static/miss${width === 320 ? "0320" : "1440"}.png?token=do-not-send'
      document.body.append(image)
      image.dispatchEvent(new Event('error'))
      image.remove()
      link.remove()
    })()`)
    await waitWrites(count + 2)
    await pause(250)
    assert.deepEqual(writes.slice(count).map(w=>w.input.code), ['DynamicChunkFailure','AssetLoadFailure'])
    assert.deepEqual(writes.slice(count).map(w=>w.input.assetKind), ['script','image'])
    assert.ok(writes.slice(count).every(w=>w.input.sameOrigin && w.input.hashedStaticAsset))
    assert.equal(await evaluate("document.getElementById('unsaved').value"), 'do-not-send')
    await evaluate("document.getElementById('unsaved').remove()")
  }
  empty = true;
  await click("Refresh");
  await wait('document.body.innerText.includes("No issues")');
  await audit("empty-320");
  unavailable = true;
  const before = writes.length;
  await evaluate(
    "window.dispatchEvent(new ErrorEvent('error',{error:new Error('report transport fails')}))",
  );
  await wait('document.body.innerText.includes("Automatic reporting failed")');
  assert.equal(
    writes.length,
    before + 1,
    "report transport failures do not recurse",
  );
  const retryReady =
    'Array.from(document.querySelectorAll("button")).some(b=>b.textContent.trim()==="Try reporting again"&&!b.disabled)';
  await wait(retryReady);
  await click("Try reporting again");
  await waitWrites(before + 2);
  await wait(retryReady);
  await click("Try reporting again");
  await waitWrites(before + 3);
  await wait(
    '!Array.from(document.querySelectorAll("button")).some(b=>b.textContent.trim()==="Try reporting again")',
  );
  assert.equal(
    writes.length,
    before + 3,
    "manual retry is bounded and does not recurse",
  );
  await audit("failed-report-320");
  assert.deepEqual(errors, []);
  writeFileSync(
    resolve(output, "report.json"),
    JSON.stringify({ reports, writes, errors }, null, 2),
  );
  console.log(
    JSON.stringify({
      screenshots: reports.length,
      writes: writes.length,
      errors,
    }),
  );
} catch (error) {
  console.error(
    JSON.stringify({
      errors,
      writes,
      body: await evaluate("document.body.innerText"),
      url: await evaluate("location.href"),
    }),
  );
  const shot = await cdp.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(
    resolve(output, "failure.png"),
    Buffer.from(shot.data, "base64"),
  );
  throw error;
} finally {
  await Promise.allSettled([...pending]);
  await browser.close();
  await server.close();
}
