// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
// The home page, built and served by scripts/test-site.sh: what it shows,
// and that it meets WCAG 2.2 AA (axe-core) in light and dark at the widths a
// phone, a tablet and a desktop use, without scrolling sideways and without a
// console error (a content-security-policy refusal is one).
import { test, expect } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import path from "node:path";
import { TAGS, describe, ringCutBy } from "./axe.js";

const WIDTHS = [360, 768, 1440];
const SCHEMES = ["light", "dark"];
const LANDMARK_RULES = ["landmark-one-main", "region", "landmark-unique", "page-has-heading-one"];
// The first screen of a laptop and of a phone, held upright.
const FIRST_SCREENS = [
  { width: 1280, height: 720 },
  { width: 390, height: 844 },
];
const RECORDING_NOTE = "Check that you may record and keep these conversations";

test.describe("what the home page shows", () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
  });

  test("the hero has the logo, the headline, the calls to action and one command", async ({ page }) => {
    const hero = page.locator(".hero");
    await expect(hero.locator("img.hero-mark")).toHaveAttribute("src", /favicon\.svg$/);
    await expect(hero.locator("h1")).toHaveText("Encrypted, multi-tenant, audited storage for vCons");
    const start = hero.getByRole("link", { name: "Get started", exact: true });
    await expect(start).toHaveClass(/button-primary/);
    await expect(start).toHaveAttribute("href", /\/docs\/install\/$/);
    const docs = hero.getByRole("link", { name: "Read the docs", exact: true });
    await expect(docs).toHaveAttribute("href", /\/docs\/$/);
    await expect(hero.locator(".quick pre code")).toHaveText("cargo install vcon-server --locked");
  });

  test("getting started is three steps, each linking its page in the first-visit order", async ({ page }) => {
    const steps = page.locator("#get-started .path > li");
    await expect(steps).toHaveCount(3);
    const pages = await steps.locator("a").evaluateAll((as) => as.map((a) => new URL(a.href).pathname));
    expect(pages).toEqual(["/docs/install/", "/docs/getting-started/", "/docs/first-vcon/"]);
  });

  test("the encryption section shows the key chain and the post-quantum section", async ({ page }) => {
    const enc = page.locator("#encryption");
    await expect(enc.locator(".chain > li")).toHaveCount(4);
    await expect(enc.getByRole("heading", { name: "Post-quantum key exchange first" })).toBeVisible();
    await expect(enc.getByRole("link", { name: "Post-quantum TLS" })).toHaveAttribute("href", /\/docs\/post-quantum-tls\/$/);
  });

  test("the numbers are tiles read from the generated data file", async ({ page }) => {
    const metrics = page.locator(".metrics");
    await expect(metrics).toHaveAttribute("data-tests", /^[0-9]+$/);
    await expect(metrics.locator(".stat")).toHaveCount(3);
    const tests = await metrics.getAttribute("data-tests");
    await expect(metrics.locator(".stat").first()).toContainText(`${tests} automated tests`);
  });

  test("the trust badges link to their sources", async ({ page }) => {
    const badges = page.locator(".badges");
    for (const href of [
      "https://github.com/NormB/vcon-server/actions/workflows/ci.yml",
      "https://scorecard.dev/viewer/?uri=github.com/NormB/vcon-server",
      "https://www.bestpractices.dev/projects/15941",
      "https://codecov.io/gh/NormB/vcon-server",
      "https://github.com/NormB/vcon-server/releases/latest",
    ]) {
      await expect(badges.locator(`a[href="${href}"]`)).toHaveCount(1);
    }
  });

  test("the guarantees are a grid of six linked cards", async ({ page }) => {
    const cards = page.locator("#features .feature");
    await expect(cards).toHaveCount(6);
    for (const card of await cards.all()) {
      await expect(card.locator("h3")).not.toBeEmpty();
      // The card's own link; its text may also cite a standard.
      await expect(card.locator(":scope > a")).toHaveAttribute("href", /\/(docs|problems)\//);
    }
  });

  test("the first look writes a -05 vCon, stores it and reads it back, with what each prints", async ({ page }) => {
    const steps = page.locator("#first-look .code-frame");
    await expect(steps).toHaveCount(3);
    await expect(steps.nth(0).locator("pre code"), "the file is a -05 vCon").toContainText('"vcon":"0.5.0"');
    await expect(steps.nth(1).locator("pre code"), "stored with the write key").toContainText("--data-binary @call.vcon");
    await expect(steps.nth(1).locator("pre code"), "at the getting-started port").toContainText(":8443");
    await expect(steps.nth(1).locator("pre.code-output"), "the real answer").toContainText("HTTP/2 201");
    await expect(steps.nth(2).locator("pre code"), "read with the read key").toContainText("$READER");
    await expect(steps.nth(2).locator("pre.code-output"), "the stored bytes").toContainText("HTTP/2 200");
  });

  test("the install and how-to slots are on the page", async ({ page }) => {
    await expect(page.locator("#install h2")).toHaveText("Install");
    await expect(page.locator("#install .code-frame").first()).toBeVisible();
    await expect(page.locator("#how-to h2")).toHaveText("How-to guides");
    expect(await page.locator("#how-to .cards a").count()).toBeGreaterThan(0);
  });

  test("the page says who it is for, with the first pages each reader needs", async ({ page }) => {
    const intro = page.locator(".intro");
    await expect(intro.getByRole("heading", { name: "Who it is for" })).toBeVisible();
    const readers = intro.locator("h2#who-it-is-for + ul > li");
    await expect(readers).toHaveCount(4);
    for (const reader of await readers.all()) {
      expect(await reader.getByRole("link").count(), "each reader has a page to start at").toBeGreaterThan(0);
    }
    // The first-visit path, in order, for the reader who runs the server.
    const first = await readers.first().getByRole("link").evaluateAll((as) => as.map((a) => new URL(a.href).pathname));
    expect(first.slice(0, 3)).toEqual(["/docs/install/", "/docs/getting-started/", "/docs/first-vcon/"]);
  });

  test("the status note names the release and links what is built", async ({ page }) => {
    const note = page.locator(".intro blockquote");
    await expect(note).toContainText(/Status: \d+\.\d+\.\d+ released\./);
    await expect(note).not.toContainText("production");
    await expect(note).toContainText("the terminal UI");
    await expect(note.getByRole("link", { name: "what is built" })).toHaveAttribute("href", /\/docs\/status\/$/);
  });

  test("the note on recording law is above the hero, labeled in text, and links its page", async ({ page }) => {
    const note = page.getByRole("note", { name: RECORDING_NOTE });
    await expect(note).toBeVisible();
    await expect(note.locator(".legal-label")).toHaveText("Important");
    await expect(note).toContainText("you are responsible for determining");
    await expect(note).toContainText("It is not legal advice.");
    await expect(note.getByRole("link", { name: "Recording and data-protection law" })).toHaveAttribute(
      "href",
      /\/docs\/recording-law\/$/,
    );
    await expect(note.getByRole("button"), "the note is not to be dismissed").toHaveCount(0);
    // Under the strip every page has, above the hero and the introduction.
    const order = await page.evaluate(() => {
      const at = (s) => document.querySelector(s).getBoundingClientRect().top;
      return [at(".legal-strip"), at(".legal-notice"), at(".hero"), at(".intro")];
    });
    expect(order[0], "the strip is above the note").toBeLessThan(order[1]);
    expect(order[1], "the note is above the hero").toBeLessThan(order[2]);
    expect(order[2], "the hero is above the introduction").toBeLessThan(order[3]);
  });

  test("the frames around the code blocks do not cut a block's focus ring", async ({ page }) => {
    for (const block of await page.locator(".code-frame pre").all()) {
      await block.focus();
      await page.keyboard.press("Shift+Tab");
      await page.keyboard.press("Tab");
      await expect(block).toBeFocused();
      expect(await block.evaluate(ringCutBy), "boxes that cut the ring").toEqual([]);
    }
  });

  test("the footer groups its links", async ({ page }) => {
    const foot = page.getByRole("contentinfo");
    for (const name of ["Docs", "Issues", "Releases", "Security policy", "AI policy", "License", "Sponsor", "Changelog", "sipnab", "scitt-server", "consent-server"]) {
      await expect(
        foot.getByRole("link", { name, exact: true }),
        `the footer has one link named ${name}`,
      ).toHaveCount(1);
    }
    await expect(foot.locator("nav h2"), "the groups sipnab.com and scitt-server.com have too").toHaveText([
      "Project",
      "Source",
      "Related projects",
    ]);
    const release = foot.getByRole("link", { name: /^v\d+\.\d+\.\d+$/ });
    await expect(release, "the release beside the name links its notes").toHaveAttribute(
      "href",
      `https://github.com/NormB/vcon-server/releases/tag/${await release.textContent()}`,
    );
    await expect(
      foot.locator('a[href*="patreon" i]'),
      "the footer has no link to Patreon",
    ).toHaveCount(0);
    await expect(
      foot.getByRole("link", { name: /patreon/i }),
      "the footer has no link named Patreon",
    ).toHaveCount(0);
  });
});

for (const size of FIRST_SCREENS) {
  test(`the note on recording law is whole on the first screen at ${size.width} by ${size.height}`, async ({ page }) => {
    await page.setViewportSize(size);
    await page.goto("/");
    const note = page.getByRole("note", { name: RECORDING_NOTE });
    // Whole: its label, its heading, its text and its link, with nothing
    // scrolled.
    await expect(note).toBeInViewport({ ratio: 1 });
    await expect(note.getByRole("heading", { name: RECORDING_NOTE })).toBeInViewport({ ratio: 1 });
    await expect(note.getByRole("link", { name: "Recording and data-protection law" })).toBeInViewport({ ratio: 1 });
    expect(await page.evaluate(() => scrollY), "the page is not scrolled").toBe(0);
    // As wide as the page's content.
    const widths = await page.evaluate(() => {
      const w = (s) => document.querySelector(s).getBoundingClientRect().width;
      const pad = parseFloat(getComputedStyle(document.querySelector(".page")).paddingLeft);
      return [w(".legal-notice"), w(".page") - 2 * pad];
    });
    expect(Math.abs(widths[0] - widths[1]), "the note is as wide as the content").toBeLessThanOrEqual(1);
  });
}

for (const scheme of SCHEMES) {
  for (const width of WIDTHS) {
    test(`the home page meets WCAG 2.2 AA in ${scheme} at ${width} px`, async ({ page }) => {
      const errors = [];
      page.on("console", (m) => {
        if (m.type() === "error") errors.push(m.text());
      });
      page.on("pageerror", (e) => errors.push(e.message));
      await page.emulateMedia({ colorScheme: scheme, reducedMotion: "reduce" });
      await page.setViewportSize({ width, height: 900 });
      await page.goto("/");

      const result = await new AxeBuilder({ page }).withTags(TAGS).analyze();
      expect(result.violations, describe(result.violations)).toEqual([]);
      // The landmark rules ran, rather than being skipped as not applicable.
      const ran = [...result.passes, ...result.violations].map((r) => r.id);
      for (const rule of LANDMARK_RULES) expect(ran, `axe did not run ${rule}`).toContain(rule);

      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
      expect(overflow, "the page scrolls sideways").toBeLessThanOrEqual(0);
      expect(errors, errors.join("\n")).toEqual([]);

      if (process.env.SITE_SCREENSHOTS) {
        await page.screenshot({
          path: path.join(process.env.SITE_SCREENSHOTS, `home-${scheme}-${width}.png`),
          fullPage: true,
        });
      }
    });
  }
}
