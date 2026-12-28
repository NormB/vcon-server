// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
// Every page the site builds, from its sitemap, meets WCAG 2.2 AA: axe-core's
// rules in light and dark on a phone and a desktop, and three AA criteria axe
// does not test: reflow at 320 px (1.4.10), focus not obscured by the sticky
// header (2.4.11), and anchor targets not scrolled under it. The home page
// has its own, closer tests in home.spec.js. Every page also shows the strip
// on recording law on its first screen, and a page that carries the callout
// shows it there too.
import { test, expect } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import { TAGS, describe } from "./axe.js";

// SITE_PAGES_PART=k/n (CI's website job, part k of n) checks every n-th page
// of the sitemap from the k-th, so the n jobs share the pages; unset, all.
function pagesPart(paths) {
  const part = process.env.SITE_PAGES_PART;
  if (!part) return paths;
  const m = /^([1-9][0-9]*)\/([1-9][0-9]*)$/.exec(part);
  if (!m || Number(m[1]) > Number(m[2])) throw new Error(`SITE_PAGES_PART is k/n with 1 <= k <= n, not ${part}`);
  return paths.filter((_, i) => i % Number(m[2]) === Number(m[1]) - 1);
}

async function sitemapPaths(request) {
  const sitemap = await (await request.get("/sitemap.xml")).text();
  const paths = [...sitemap.matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => new URL(m[1]).pathname);
  expect(paths.length, "the sitemap lists the docs and problem pages").toBeGreaterThan(20);
  return pagesPart(paths);
}

// The first screen of a laptop and of a phone, held upright.
const FIRST_SCREENS = [
  { width: 1280, height: 720 },
  { width: 390, height: 844 },
];

// The part of the viewport the site header covers: its bottom edge while it
// is pinned (sticky or fixed) and on screen, else 0.
function headerCover() {
  const h = document.querySelector("header.top");
  if (!h) return 0;
  const pos = getComputedStyle(h).position;
  if (pos !== "sticky" && pos !== "fixed") return 0;
  return Math.max(0, h.getBoundingClientRect().bottom);
}

// A test for each scheme and width, for the same reason as the focus test's.
for (const scheme of ["light", "dark"]) {
  for (const width of [360, 1440]) {
    test(`every page meets WCAG 2.2 AA in ${scheme} at ${width} px`, async ({ page, request }) => {
      test.setTimeout(15 * 60 * 1000);
      const paths = await sitemapPaths(request);
      const found = [];
      await page.emulateMedia({ colorScheme: scheme, reducedMotion: "reduce" });
      await page.setViewportSize({ width, height: 900 });
      for (const p of paths) {
        await page.goto(p);
        const { violations } = await new AxeBuilder({ page }).withTags(TAGS).analyze();
        if (violations.length) found.push(`${p}\n${describe(violations)}`);
      }
      expect(found, found.join("\n\n")).toEqual([]);
    });
  }
}

test("every page shows the strip on recording law first under the header, and links the page in the top navigation", async ({ page, request }) => {
  test.setTimeout(10 * 60 * 1000);
  // The page a wrong address gets is not in the sitemap.
  const paths = [...(await sitemapPaths(request)), "/404.html"];
  const found = [];
  for (const size of FIRST_SCREENS) {
    await page.setViewportSize(size);
    for (const p of paths) {
      await page.goto(p);
      const problem = await page.evaluate(() => {
        const main = document.querySelector("main");
        const strip = main.querySelector(':scope > p.legal-strip[role="note"][aria-label="Recording law"]');
        if (!strip) return "no strip in main";
        if (strip !== main.firstElementChild) return "the strip is not the first thing in main";
        const text = strip.textContent.replace(/\s+/g, " ").trim();
        if (!/is regulated\. You are responsible for making sure yours is lawful: Recording law by jurisdiction\.$/.test(text)) {
          return `the strip says: ${text}`;
        }
        if (!strip.querySelector('a[href$="/docs/recording-law/"]')) return "the strip does not link the page";
        if (strip.querySelector("button")) return "the strip has a button";
        const r = strip.getBoundingClientRect();
        const header = document.querySelector("header.top").getBoundingClientRect();
        if (scrollY !== 0 || r.top < header.bottom - 1 || r.bottom > innerHeight) {
          return `the strip spans ${Math.round(r.top)} to ${Math.round(r.bottom)}, the header ends at ${Math.round(header.bottom)}, the screen at ${innerHeight}`;
        }
        if (Math.abs(r.width - document.documentElement.clientWidth) > 1) return `the strip is ${Math.round(r.width)} px wide`;
        const nav = document.querySelector('nav.top-nav a[href$="/docs/recording-law/"]');
        if (!nav || nav.textContent !== "Recording law") return "the top navigation does not link the page";
        return null;
      });
      if (problem) found.push(`${p} at ${size.width} px: ${problem}`);
    }
  }
  expect(found, found.join("\n")).toEqual([]);
});

test("a page that carries the callout on recording law shows it whole on the first screen, under its title", async ({ page, request }) => {
  test.setTimeout(10 * 60 * 1000);
  const paths = await sitemapPaths(request);
  const found = [];
  const carrying = new Set();
  for (const size of FIRST_SCREENS) {
    await page.setViewportSize(size);
    for (const p of paths) {
      await page.goto(p);
      const callout = page.locator('article .legal-callout[role="note"]');
      if ((await callout.count()) === 0) continue;
      carrying.add(p);
      const problem = await callout.evaluate((el) => {
        const text = el.textContent.replace(/\s+/g, " ").trim();
        if (!text.startsWith("Important Check that you may record and keep these conversations.")) return `it opens: ${text.slice(0, 80)}`;
        if (!text.includes("you are responsible for determining") || !text.endsWith("It is not legal advice.")) return `it says: ${text}`;
        if (!el.querySelector('a[href$="/docs/recording-law/"]')) return "it does not link the page";
        const r = el.getBoundingClientRect();
        const title = document.querySelector("article h1").getBoundingClientRect();
        if (r.top < title.bottom - 1) return "it is above the page's title";
        if (scrollY !== 0 || r.top < 0 || r.bottom > innerHeight) {
          return `it spans ${Math.round(r.top)} to ${Math.round(r.bottom)} of a screen ${innerHeight} high`;
        }
        return null;
      });
      if (problem) found.push(`${p} at ${size.width} px: ${problem}`);
    }
  }
  expect(found, found.join("\n")).toEqual([]);
  // Which pages carry it is held by crates/vcon-server/tests/recording_law_docs.rs;
  // here, that the pages a first visit reads are among them (each in the
  // part of the pages that checks it).
  const firstVisit = ["/docs/install/", "/docs/getting-started/", "/docs/first-vcon/", "/docs/sipnab/"];
  for (const p of firstVisit.filter((p) => paths.includes(p))) {
    expect([...carrying], `${p} carries the callout`).toContain(p);
  }
});

test("no page scrolls sideways at 320 px (WCAG 1.4.10 reflow)", async ({ page, request }) => {
  test.setTimeout(10 * 60 * 1000);
  const paths = await sitemapPaths(request);
  await page.setViewportSize({ width: 320, height: 700 });
  const found = [];
  for (const p of paths) {
    await page.goto(p);
    const over = await page.evaluate(() => {
      const vw = document.documentElement.clientWidth;
      const wide = [...document.querySelectorAll("body *")]
        .filter((e) => e.getBoundingClientRect().right > vw + 1 && !e.parentElement.closest("pre, table"))
        .map((e) => `${e.tagName.toLowerCase()} "${(e.textContent || "").trim().slice(0, 50)}"`);
      return { by: document.documentElement.scrollWidth - vw, wide: wide.slice(0, 3) };
    });
    if (over.by > 0) found.push(`${p}: ${over.by} px, ${over.wide.join(", ")}`);
  }
  expect(found, found.join("\n")).toEqual([]);
});

// The header's height is what the page's scroll-padding allows for, which
// holds only while its name, its links and the search box share one row. On
// 2026-12-15 a sixth link wrapped the search box under them at 900 px in
// CI's fonts, and the pinned header covered 63 focus stops.
test("the header is pinned only where it is one row", async ({ page }) => {
  for (const width of [860, 1000, 1024, 1100, 1440]) {
    await page.setViewportSize({ width, height: 700 });
    await page.goto("/docs/install/");
    await expect(page.locator("#search")).toBeVisible();
    const header = await page.evaluate(() => {
      const top = document.querySelector("header.top");
      const name = top.querySelector(".name").getBoundingClientRect();
      const search = top.querySelector("#search").getBoundingClientRect();
      return {
        pinned: getComputedStyle(top).position === "sticky",
        oneRow: search.top < name.bottom,
        height: Math.round(top.getBoundingClientRect().height),
        padding: parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) || 0,
      };
    });
    expect(header.pinned, `pinned at ${width} px`).toBe(width >= 1024);
    if (header.pinned) {
      expect(header.oneRow, `one row at ${width} px, ${header.height} px high`).toBe(true);
      expect(header.height, `the scroll padding covers the header at ${width} px`).toBeLessThanOrEqual(header.padding);
    }
  }
});

// A test for each width: with more than one worker they run side by side, and
// each has a limit of its own.
for (const width of [360, 900, 1440]) {
  test(`no keyboard focus is hidden under the header at ${width} px (WCAG 2.4.11)`, async ({ page, request }) => {
    test.setTimeout(15 * 60 * 1000);
    const paths = await sitemapPaths(request);
    const found = [];
    await page.setViewportSize({ width, height: 700 });
    for (const p of paths) {
      await page.goto(p);
      // Backward from the end of the page: the browser scrolls each stop to
      // the top edge, where a pinned header would cover it. The page looks at
      // each stop itself, as the next Tab arrives and before it moves the
      // focus, so a stop costs one key press and no question to the page.
      const stops = await page.evaluate((cover) => {
        const headerCover = new Function(`return (${cover})()`);
        const seen = (window.focusStops = { count: 0, end: false, hidden: [] });
        seen.look = () => {
          const e = document.activeElement;
          if (!e || e === document.body) seen.end = true;
          if (seen.end) return;
          seen.count++;
          if (e.closest("header.top") || e.classList.contains("skip")) return;
          const r = e.getBoundingClientRect();
          const top = headerCover();
          if (r.bottom <= top + 1 || r.top >= innerHeight) {
            seen.hidden.push(`${e.tagName.toLowerCase()} "${(e.textContent || "").trim().slice(0, 40)}" spans ${Math.round(r.top)} to ${Math.round(r.bottom)}, header covers 0 to ${Math.round(top)}`);
          }
        };
        addEventListener("keydown", (event) => event.key === "Tab" && seen.look(), true);
        [...document.querySelectorAll("footer a")].pop().focus();
        return document.querySelectorAll('a[href], input:not([type="hidden"]), button, [tabindex="0"]').length;
      }, headerCover.toString());
      await page.keyboard.down("Shift");
      for (let i = 1; i <= stops; i++) {
        await page.keyboard.press("Tab");
        if (i % 16 === 0 && (await page.evaluate(() => window.focusStops.end))) break;
      }
      await page.keyboard.up("Shift");
      const { count, hidden } = await page.evaluate(() => {
        window.focusStops.look();
        return { count: window.focusStops.count, hidden: window.focusStops.hidden };
      });
      expect(count, `${p}: the focus went back from the footer through the page`).toBeGreaterThan(10);
      for (const h of hidden) found.push(`${p}: ${h}`);
    }
    expect(found, `${found.length} focus stops hidden:\n${found.slice(0, 40).join("\n")}`).toEqual([]);
  });
}

test("a link to a place on a page shows that place below the header", async ({ page, request }) => {
  test.setTimeout(10 * 60 * 1000);
  const paths = await sitemapPaths(request);
  const found = [];
  for (const width of [360, 1440]) {
    await page.setViewportSize({ width, height: 700 });
    for (const p of paths) {
      await page.goto(p);
      const targets = await page.$$eval('a[href^="#"]', (as) => [...new Set(as.map((a) => a.getAttribute("href")).filter((h) => h.length > 1))].slice(0, 8));
      for (const hash of targets) {
        await page.goto(p + hash);
        const under = await page.evaluate(
          ([id, cover]) => {
            const t = document.getElementById(decodeURIComponent(id.slice(1)));
            if (!t) return `${id} names no element`;
            const top = new Function(`return (${cover})()`)();
            const r = t.getBoundingClientRect();
            // A target at the page's very top cannot scroll further down.
            const atTop = scrollY === 0;
            return r.top < top - 1 && !atTop ? `${id} top ${Math.round(r.top)} under the header to ${Math.round(top)}` : null;
          },
          [hash, headerCover.toString()],
        );
        if (under) found.push(`${p} at ${width} px: ${under}`);
      }
    }
  }
  expect(found, found.join("\n")).toEqual([]);
});
