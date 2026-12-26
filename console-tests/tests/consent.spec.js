// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
// The console under a tenant that requires consent: a read that is refused
// for want of a purpose asks the operator for one and goes again with it,
// each refusal is shown as a reason, and a vCon's consent record can be
// shown beside it.
import { test, expect, signIn, store, vcon, openView, uuidV8 } from "./fixtures.js";

/** Turns `consent_required` on for the tenant, through its administrator's key. */
async function requireConsent(request, tenant) {
  const answer = await request.put("/tenant/settings", {
    headers: { Authorization: `Bearer ${await tenant.key(["tenant_admin"])}` },
    data: { consent_required: true },
  });
  expect(answer.ok(), `PUT /tenant/settings: ${answer.status()}`).toBeTruthy();
}

/** Sets the consent record of `uuid`. */
async function consent(request, tenant, uuid, record) {
  const answer = await request.put(`/vcons/${uuid}/consent`, {
    headers: { Authorization: `Bearer ${await tenant.key(["write"])}` },
    data: record,
  });
  expect(answer.status(), `PUT consent: ${await answer.text()}`).toBe(200);
}

/** A vCon in a tenant that requires consent, with `record` unless it is null. */
async function ready(request, tenant, record) {
  const uuid = uuidV8();
  await store(request, await tenant.key(["write"]), vcon(uuid, "a call"));
  if (record !== null) {
    await consent(request, tenant, uuid, record);
  }
  await requireConsent(request, tenant);
  return uuid;
}

/** The `Purpose` header of each read of `uuid` the page sends, in order. */
function purposes(page, uuid) {
  const sent = [];
  page.on("request", (asked) => {
    const url = new URL(asked.url());
    if (url.pathname === `/vcons/${uuid}`) {
      sent.push(asked.headers()["purpose"] ?? null);
    }
  });
  return sent;
}

async function openByUuid(page, uuid) {
  await openView(page, "vcons");
  await page.fill("#uuid", uuid);
  await page.click("#open-uuid");
}

/** States `purpose` in the prompt. */
async function state(page, purpose) {
  await page.fill("#purpose", purpose);
  await page.click("#purpose-form button[type=submit]");
}

const FULL = { purposes: ["support"], scope: "full", granted_by: "caller" };

test("a read refused for want of a purpose asks for one, reads again with it and keeps it", async ({ page, request, tenant }) => {
  const uuid = await ready(request, tenant, FULL);
  const sent = purposes(page, uuid);
  await signIn(page, await tenant.key(["read"]));
  await openByUuid(page, uuid);
  await expect(page.locator("#purpose-form")).toBeVisible();
  await expect(page.locator("#vcon-message")).toContainText("requires a purpose");
  await expect(page.locator("#vcon")).toBeHidden();
  await state(page, "support");
  await expect(page.locator("#vcon")).toBeVisible();
  await expect(page.locator("#purpose-form")).toBeHidden();
  await expect(page.locator("#vcon-message")).toHaveText("");
  expect(sent, "the first read stated none, the second one").toEqual([null, "support"]);
  await page.click("#reveal");
  await expect(page.locator("#vcon-body")).toContainText(uuid);
  expect(sent.slice(2), "a reveal carries the purpose without asking again").toEqual(["support"]);
  await expect(page.locator("#purpose-form")).toBeHidden();
});

test("the list names only what a purpose allows, and asks for none by itself", async ({ page, request, tenant }) => {
  const hidden = uuidV8();
  await store(request, await tenant.key(["write"]), vcon(hidden, "no record"));
  const uuid = await ready(request, tenant, FULL);
  await signIn(page, await tenant.key(["read"]));
  await openView(page, "vcons");
  await expect(page.locator("#vcon-list-message")).toContainText("requires a purpose");
  await expect(page.locator("#purpose-form")).toBeHidden();
  await page.click("#list-purpose");
  await state(page, "support");
  const rows = page.locator("#vcon-list tbody tr");
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText(uuid);
  await expect(page.locator("#vcon-list")).not.toContainText(hidden);
  await page.click("#list-purpose");
  await state(page, "marketing");
  await expect(rows).toHaveCount(0);
  await expect(page.locator("#list-purpose")).toBeVisible();
});

test("a purpose the record does not list is refused with its reason and asked for again", async ({ page, request, tenant }) => {
  const uuid = await ready(request, tenant, FULL);
  await signIn(page, await tenant.key(["read"]));
  await openByUuid(page, uuid);
  await state(page, "marketing");
  await expect(page.locator("#vcon-message")).toContainText("does not list this purpose");
  await expect(page.locator("#purpose")).toHaveValue("marketing");
  await state(page, "support");
  await expect(page.locator("#vcon")).toBeVisible();
});

test("a vCon with no consent in force is refused with its reason and no purpose helps", async ({ page, request, tenant }) => {
  const uuid = await ready(request, tenant, null);
  await signIn(page, await tenant.key(["read"]));
  await openByUuid(page, uuid);
  await state(page, "support");
  await expect(page.locator("#vcon-message")).toContainText("No consent is in force");
  await expect(page.locator("#purpose-form")).toBeHidden();
  await expect(page.locator("#vcon")).toBeHidden();
});

test("a summary scope opens the masked view and refuses a reveal with its reason", async ({ page, request, tenant }) => {
  const uuid = await ready(request, tenant, { purposes: ["support"], scope: "summary" });
  await signIn(page, await tenant.key(["read"]));
  await openByUuid(page, uuid);
  await state(page, "support");
  await expect(page.locator("#vcon")).toBeVisible();
  await page.click("#reveal");
  await expect(page.locator("#vcon-message")).toContainText("allows a summary only");
  await expect(page.locator("#vcon-body")).toBeHidden();
  await expect(page.locator("#purpose-form")).toBeHidden();
});

test("cancelling the prompt leaves the refusal shown and no read is made", async ({ page, request, tenant }) => {
  const uuid = await ready(request, tenant, FULL);
  const sent = purposes(page, uuid);
  await signIn(page, await tenant.key(["read"]));
  await openByUuid(page, uuid);
  await page.click("#purpose-cancel");
  await expect(page.locator("#purpose-form")).toBeHidden();
  await expect(page.locator("#vcon-message")).toContainText("requires a purpose");
  expect(sent, "one read, with no purpose").toEqual([null]);
});

test("a purpose that is not one word is refused by the page before any read", async ({ page, request, tenant }) => {
  const uuid = await ready(request, tenant, FULL);
  const sent = purposes(page, uuid);
  await signIn(page, await tenant.key(["read"]));
  await openByUuid(page, uuid);
  await state(page, "Customer Support");
  await expect(page.locator("#purpose-prompt")).toContainText("one word");
  await expect(page.locator("#purpose-form")).toBeVisible();
  expect(sent, "nothing was sent with it").toEqual([null]);
});

test("the purpose is forgotten at sign-out", async ({ page, request, tenant }) => {
  const uuid = await ready(request, tenant, FULL);
  const sent = purposes(page, uuid);
  const token = await tenant.key(["read"]);
  await signIn(page, token);
  await openByUuid(page, uuid);
  await state(page, "support");
  await expect(page.locator("#vcon")).toBeVisible();
  await page.click("#sign-out");
  await signIn(page, token);
  await openByUuid(page, uuid);
  await expect(page.locator("#purpose-form")).toBeVisible();
  await expect(page.locator("#purpose")).toHaveValue("");
  expect(sent.at(-1), "the read after sign-in stated none").toBeNull();
});

test("a tenant that does not require consent is never asked for a purpose", async ({ page, request, tenant }) => {
  const uuid = uuidV8();
  await store(request, await tenant.key(["write"]), vcon(uuid, "a call"));
  await signIn(page, await tenant.key(["read"]));
  await openByUuid(page, uuid);
  await expect(page.locator("#vcon")).toBeVisible();
  await expect(page.locator("#purpose-form")).toBeHidden();
});

test("the consent record is shown beside the vCon when asked for", async ({ page, request, tenant }) => {
  const uuid = await ready(request, tenant, { ...FULL, expires_at: "2099-01-02T03:04:05Z" });
  await signIn(page, await tenant.key(["read"]));
  await openByUuid(page, uuid);
  await state(page, "support");
  await page.click("#show-consent");
  const record = page.locator("#vcon-consent");
  await expect(record).toContainText("in force");
  await expect(record).toContainText("support");
  await expect(record).toContainText("full");
  await expect(record).toContainText("2099-01-02 03:04:05 UTC+00:00");
  await expect(record).toContainText("caller");
});

test("a vCon with no consent record says so, and a revoked record is shown as revoked", async ({ page, request, tenant }) => {
  const bare = uuidV8();
  await store(request, await tenant.key(["write"]), vcon(bare, "a call"));
  const revoked = uuidV8();
  await store(request, await tenant.key(["write"]), vcon(revoked, "a call"));
  await consent(request, tenant, revoked, FULL);
  const gone = await request.delete(`/vcons/${revoked}/consent`, {
    headers: { Authorization: `Bearer ${await tenant.key(["write"])}` },
  });
  expect(gone.status(), "revoked").toBe(204);
  await signIn(page, await tenant.key(["read"]));
  await openByUuid(page, bare);
  await page.click("#show-consent");
  await expect(page.locator("#vcon-consent-state")).toHaveText("This vCon has no consent record.");
  await expect(page.locator("#vcon-consent")).toHaveText("");
  await openByUuid(page, revoked);
  await expect(page.locator("#vcon-consent-state"), "the record of the last vCon is not kept").toHaveText("");
  await page.click("#show-consent");
  await expect(page.locator("#vcon-consent")).toContainText("revoked");
});
