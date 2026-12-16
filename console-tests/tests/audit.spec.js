// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
// The audit view: the key's tenant log for an audit key, the admin log for
// an operator key, a page at a time, as the API serves them.
import { randomUUID } from "node:crypto";
import { test, expect, signIn, vcon, store, openView, auditLog, operatorKey } from "./fixtures.js";
import { utc } from "../../crates/vcon-server/console/format.js";

/** The rows of the audit table, as the records' fields in column order. */
function fields(r) {
  return [r.seq, utc(r.at), r.actor, r.action, r.target ?? "", r.version ?? "", r.status ?? "", r.count].map(String);
}

test("an audit key reads its tenant's log, a page at a time", async ({ page, request, tenant }) => {
  const uuid = randomUUID();
  const reader = await tenant.key(["read"]);
  await store(request, await tenant.key(["write"]), vcon(uuid, "read often"));
  for (let i = 0; i < 60; i++) {
    expect((await request.get(`/vcons/${uuid}`, { headers: { Authorization: `Bearer ${reader}` } })).status()).toBe(200);
  }
  const auditor = await tenant.key(["audit"]);
  await signIn(page, auditor);
  await openView(page, "audit");
  const rows = page.locator("#audit-log tbody tr");
  await expect(rows).toHaveCount(50);
  await page.click("#audit-more");
  await expect(page.locator("#audit-more")).toBeHidden();
  const shown = [];
  for (const r of await rows.all()) {
    shown.push(await r.locator("td").allTextContents());
  }
  expect(shown.length).toBeGreaterThan(60);
  // The same records, field for field, as the API serves them; the API's
  // own read is recorded after everything the console showed.
  const log = await auditLog(request, auditor, "/audit");
  expect(shown).toEqual(log.slice(0, shown.length).map(fields));
  expect(shown.filter((r) => r[3] === "read")).toHaveLength(60);
});

test("an operator key reads the admin log", async ({ page, tenant }) => {
  await signIn(page, operatorKey);
  await openView(page, "audit");
  await expect(page.locator("#audit-title")).toHaveText("Admin log");
  const rows = page.locator("#audit-log tbody tr");
  const more = page.locator("#audit-more");
  await expect(rows.first()).toBeVisible();
  // One click per page, each only once the page before it has arrived: the
  // button stays visible while a page is in flight, and a second click then
  // would load the same page again.
  while (await more.isVisible()) {
    const before = await rows.count();
    await more.click();
    await expect.poll(() => rows.count(), { message: "the next page arrives" }).toBeGreaterThan(before);
  }
  const seqs = (await rows.locator("td:first-child").allTextContents()).map(Number);
  expect(new Set(seqs).size, "each record is shown once").toBe(seqs.length);
  await expect(page.locator(`#audit-log tbody tr:has-text("${tenant.id}")`).first()).toContainText("tenant_create");
});

test("a record with no status, such as a listener that filled, has an empty status cell", async ({ page }) => {
  // The admin log as the server writes it when a listener filled: the
  // record answers no request, so its status is null.
  const filled = { seq: 1, at: "2026-10-23T12:34:00Z", actor: "", action: "listener_full", target: "listen", version: null, status: null, count: 3 };
  const answered = { seq: 2, at: "2026-10-23T12:35:00Z", actor: "cli", action: "tenant_list", target: null, version: null, status: 200, count: 1 };
  await page.route("**/admin/audit?*", (route) =>
    route.fulfill({ status: 200, contentType: "application/jsonl", body: `${JSON.stringify(filled)}\n${JSON.stringify(answered)}\n` }),
  );
  await signIn(page, operatorKey);
  await openView(page, "audit");
  const rows = page.locator("#audit-log tbody tr");
  await expect(rows).toHaveCount(2);
  expect(await rows.nth(0).locator("td").allTextContents(), "nothing where the status would be").toEqual(fields(filled));
  expect(await rows.nth(0).locator("td").nth(6).textContent(), "not the word null, and not a number").toBe("");
  expect(await rows.nth(1).locator("td").nth(6).textContent(), "a record with a status still shows it").toBe("200");
});

test("a key without audit gets no audit view", async ({ page, tenant }) => {
  await signIn(page, await tenant.key(["read", "legal"]));
  await expect(page.locator('#views button[data-view="vcons"]')).toBeVisible();
  await expect(page.locator('#views button[data-view="audit"]')).toHaveCount(0);
});
