// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
// What the console works out before it shows anything: times in UTC, the
// server's masked view read and checked, the parts a Reveal shows and what
// a refusal means. These run in Node, on the same file the server serves,
// with no browser and no server. The masked view itself is the server's
// rule (crates/vcon-server/src/masked.rs, tested there and through the
// console's display in masked-view.spec.js).
import { readFileSync } from "node:fs";
import { test, expect } from "@playwright/test";
import {
  utc,
  maskedView,
  maskedPath,
  VIEW_UNREADABLE,
  refusalText,
  purposeAsked,
  isPurpose,
  consentRows,
  section,
  links,
  redactionNotes,
  REDACTIONS_NAMED,
  shown,
  DISPLAY_LIMIT,
} from "../../crates/vcon-server/console/format.js";
import * as format from "../../crates/vcon-server/console/format.js";

/** A value as base64url, as a JWS carries its header and payload. */
function b64url(value) {
  return Buffer.from(JSON.stringify(value)).toString("base64url");
}

test.describe("times", () => {
  test("a UTC time is shown to the second with its offset stated", () => {
    expect(utc("2026-10-23T12:00:00Z")).toBe("2026-10-23 12:00:00 UTC+00:00");
  });
  test("a time with another offset is converted to UTC", () => {
    expect(utc("2026-10-23T14:30:05+02:00")).toBe("2026-10-23 12:30:05 UTC+00:00");
  });
  test("fractions of a second are dropped, not rounded up", () => {
    expect(utc("2026-10-23T12:00:00.999999Z")).toBe("2026-10-23 12:00:00 UTC+00:00");
  });
  test("no time is shown as nothing", () => {
    expect(utc(null)).toBe("");
    expect(utc(undefined)).toBe("");
    expect(utc("")).toBe("");
  });
  test("text that is not a time is shown as it was sent", () => {
    expect(utc("yesterday")).toBe("yesterday");
  });
  test("a value that is not text is shown as text, never read as a clock time", () => {
    expect(utc(1761220800)).toBe("1761220800");
  });
});

/** The summaries the server's rule makes of its test cases (src/masked.rs). */
const MASKED_CASES = JSON.parse(
  readFileSync(new URL("../../crates/vcon-server/tests/data/masked-cases.json", import.meta.url), "utf8"),
);

/** A masked view as the server writes it, with a recording. */
function view(changes = {}) {
  return {
    form: "unsigned",
    created: "2026-11-10 09:15:00 UTC+00:00",
    subject: "present, hidden",
    parties: ["Party 1: number ending 0142; name hidden"],
    dialogs: 1,
    dialog: ["Dialog 1: recording, no start, 95 s, party 1; content hidden"],
    sessions: 1,
    session: ["Session 1: no start, no length, party 1; dialog 1"],
    events: null,
    event: [],
    seconds: 95,
    attachments: 0,
    analyses: 1,
    links: 0,
    signature: null,
    recordings: [{ dialog: 1, type: "audio/wav" }],
    ...changes,
  };
}

/** `view()` without the field `name`. */
function without(name) {
  const made = view();
  delete made[name];
  return made;
}

/** The fields every masked view must hold. */
const REQUIRED = ["form", "created", "subject", "parties", "dialogs", "dialog", "seconds", "attachments", "analyses", "links", "signature"];

test.describe("the server's masked view", () => {
  // Success.
  test("a masked view is read as the summary it holds", () => {
    expect(maskedView(JSON.stringify(view()))).toEqual(view());
  });
  test("each summary of the server's rule is read back as itself", () => {
    expect(MASKED_CASES.length).toBeGreaterThan(20);
    for (const { name, summary } of MASKED_CASES) {
      expect(maskedView(JSON.stringify(summary)), name).toEqual(summary);
    }
  });
  test("a signed vCon's view keeps the header fields it names", () => {
    const signature = { alg: "RS256", kid: "key-1", x5t: "" };
    expect(maskedView(JSON.stringify(view({ form: "signed (JWS)", signature }))).signature).toEqual(signature);
  });
  test("the recordings are kept in the order the server lists them", () => {
    const recordings = [
      { dialog: 3, type: "audio/ogg" },
      { dialog: 1, type: "audio/wav" },
    ];
    expect(maskedView(JSON.stringify(view({ recordings }))).recordings).toEqual(recordings);
  });
  test("a view from a server older than sessions and events has neither", () => {
    const older = view();
    for (const name of ["sessions", "session", "events", "event"]) {
      delete older[name];
    }
    expect(maskedView(JSON.stringify(older))).toEqual(view({ sessions: null, session: [], events: null, event: [] }));
  });
  test("a count of sessions or events that is not null or a whole number from zero is no view", () => {
    for (const name of ["sessions", "events"]) {
      for (const value of [-1, 1.5, "1", [], {}]) {
        expect(maskedView(JSON.stringify(view({ [name]: value }))), `${name} ${JSON.stringify(value)}`).toBeNull();
      }
    }
    for (const name of ["session", "event"]) {
      for (const value of ["Session 1", [7], [null], {}, null]) {
        expect(maskedView(JSON.stringify(view({ [name]: value }))), `${name} ${JSON.stringify(value)}`).toBeNull();
      }
    }
  });
  test("the masked view is asked for as the only parameter of the read", () => {
    expect(maskedPath("/vcons/0199e5c6-0d7a-7c11-8000-000000000001")).toBe("/vcons/0199e5c6-0d7a-7c11-8000-000000000001?view=masked");
    expect(maskedPath("/legal/vcons/u/versions/v")).toBe("/legal/vcons/u/versions/v?view=masked");
  });
  test("what the console says of an unreadable view tells the user what to do", () => {
    expect(VIEW_UNREADABLE).toBe(
      "The server's masked view of this vCon could not be read. Open it again; if this repeats, tell the server's operator.",
    );
  });

  // Failure.
  test("text that is not JSON is no view", () => {
    for (const text of ["", "not JSON", "{", "<html>"]) {
      expect(maskedView(text), text).toBeNull();
    }
  });
  test("JSON that is not an object is no view", () => {
    for (const text of ["[]", "null", '"text"', "7", "true", JSON.stringify([view()])]) {
      expect(maskedView(text), text).toBeNull();
    }
  });
  test("a view without one of its fields is no view", () => {
    for (const name of REQUIRED) {
      expect(maskedView(JSON.stringify(without(name))), name).toBeNull();
    }
  });
  test("a text field that is not text is no view", () => {
    for (const name of ["form", "created", "subject"]) {
      for (const value of [null, 7, [], {}]) {
        expect(maskedView(JSON.stringify(view({ [name]: value }))), `${name} ${JSON.stringify(value)}`).toBeNull();
      }
    }
  });
  test("a count that is not a whole number from zero is no view", () => {
    for (const name of ["dialogs", "attachments", "analyses", "links"]) {
      for (const value of [-1, 1.5, "1", null]) {
        expect(maskedView(JSON.stringify(view({ [name]: value }))), `${name} ${JSON.stringify(value)}`).toBeNull();
      }
    }
  });
  test("seconds that are not a number are no view", () => {
    for (const value of ["95", null, [95]]) {
      expect(maskedView(JSON.stringify(view({ seconds: value }))), JSON.stringify(value)).toBeNull();
    }
  });
  test("a list of lines that is not a list of text is no view", () => {
    for (const name of ["parties", "dialog"]) {
      for (const value of ["Party 1", [7], [null], ["a", {}], {}]) {
        expect(maskedView(JSON.stringify(view({ [name]: value }))), `${name} ${JSON.stringify(value)}`).toBeNull();
      }
    }
  });
  test("a signature that is not a header of three text fields is no view", () => {
    for (const signature of ["RS256", [], { alg: "RS256", kid: "k" }, { alg: 7, kid: "", x5t: "" }, { alg: "", kid: "", x5t: null }]) {
      expect(maskedView(JSON.stringify(view({ signature }))), JSON.stringify(signature)).toBeNull();
    }
  });
  test("recordings that are not a list of dialog numbers and types are no view", () => {
    for (const recordings of [
      null,
      "dialog 1",
      { dialog: 1, type: "audio/wav" },
      [null],
      [{ dialog: 0, type: "audio/wav" }],
      [{ dialog: 1.5, type: "audio/wav" }],
      [{ dialog: "1", type: "audio/wav" }],
      [{ dialog: 1 }],
      [{ dialog: 1, type: 7 }],
    ]) {
      expect(maskedView(JSON.stringify(view({ recordings }))), JSON.stringify(recordings)).toBeNull();
    }
  });
  test("a path that already has a query or a fragment is refused", () => {
    expect(() => maskedPath("/vcons/u?reveal=all")).toThrow(RangeError);
    expect(() => maskedPath("/vcons/u#x")).toThrow(RangeError);
    expect(() => maskedPath("/vcons/u?view=masked")).toThrow(RangeError);
  });

  // Edge.
  test("a view from an older server, without recordings, has none", () => {
    expect(maskedView(JSON.stringify(without("recordings"))).recordings).toEqual([]);
  });
  test("fields the console does not show are dropped", () => {
    const got = maskedView(JSON.stringify(view({ body: "hello there", recordings: [{ dialog: 1, type: "audio/wav", body: "AAAA" }] })));
    expect(got).toEqual(view());
    expect(JSON.stringify(got)).not.toContain("hello there");
    expect(JSON.stringify(got)).not.toContain("AAAA");
  });
  test("a signature's other header fields are dropped", () => {
    const got = maskedView(JSON.stringify(view({ signature: { alg: "RS256", kid: "", x5t: "", x5c: ["MIIB"] } })));
    expect(got.signature).toEqual({ alg: "RS256", kid: "", x5t: "" });
  });
  test("seconds of any size or fraction are read as sent", () => {
    for (const seconds of [0, 0.30000000000000004, 1e21, -1]) {
      expect(maskedView(JSON.stringify(view({ seconds }))).seconds, String(seconds)).toBe(seconds);
    }
  });
  test("empty text and empty lists are a view", () => {
    const got = maskedView(JSON.stringify(view({ created: "", parties: [], dialog: [], dialogs: 0, recordings: [] })));
    expect(got.created).toBe("");
    expect(got.parties).toEqual([]);
    expect(got.recordings).toEqual([]);
  });
  test("a field named like one every object has is not read from the object", () => {
    // A member named __proto__ first, then the view's other fields: the
    // JSON text is built by joining, so nothing in it is replaced.
    const rest = JSON.stringify(without("form")).slice(1);
    const text = `{"__proto__":{"form":"unsigned"},${rest}`;
    expect(text.startsWith('{"__proto__":{"form":"unsigned"},"created":')).toBe(true);
    expect(maskedView(text)).toBeNull();
  });
  test("a recording of a type the console does not know is kept for the player to refuse", () => {
    expect(maskedView(JSON.stringify(view({ recordings: [{ dialog: 2, type: "audio/flac" }] }))).recordings).toEqual([
      { dialog: 2, type: "audio/flac" },
    ]);
  });
});

test.describe("refusals", () => {
  test("a refusal names the problem, its status and what to do", () => {
    expect(refusalText(404, "No such vCon")).toBe(
      "No such vCon (404). Check the uuid or id: it may be deleted or belong to another tenant.",
    );
  });
  test("a deleted vCon is told where it can still be found", () => {
    expect(refusalText(410, "Gone")).toBe(
      "Gone (410). It was deleted: a key with the legal scope can still find it in the Legal view.",
    );
  });
  test("a key that is no longer accepted is told to sign in again", () => {
    expect(refusalText(401, "Unauthorized")).toBe("Unauthorized (401). Sign in again with a key the server accepts.");
  });
  test("a missing scope is told which kind of key is needed", () => {
    expect(refusalText(403, "Forbidden")).toBe("Forbidden (403). Sign in with a key that holds the scope this needs.");
  });
  test("a key on the listener that serves the other kind is told to use the other address", () => {
    expect(
      refusalText(403, "This listener does not serve this kind of key", "https://vcon-server.com/problems/wrong-listener"),
    ).toBe(
      "This listener does not serve this kind of key (403). " +
        "Open the console at the server's other address and sign in there: " +
        "one address serves tenant keys and the other serves operator keys.",
    );
  });
  test("a missing scope keeps its own advice when the problem type is forbidden", () => {
    expect(refusalText(403, "Forbidden", "https://vcon-server.com/problems/forbidden")).toBe(
      "Forbidden (403). Sign in with a key that holds the scope this needs.",
    );
  });
  test("a problem type that is not text, or is absent, changes nothing", () => {
    for (const type of [undefined, null, 7, {}, ["https://vcon-server.com/problems/wrong-listener"], ""]) {
      expect(refusalText(403, "Forbidden", type)).toBe("Forbidden (403). Sign in with a key that holds the scope this needs.");
    }
  });
  test("only a type that ends in the problem's name is the wrong listener", () => {
    for (const type of ["wrong-listener/other", "https://example.com/problems/wrong-listener-not", "WRONG-LISTENER"]) {
      expect(refusalText(403, "Forbidden", type)).toBe("Forbidden (403). Sign in with a key that holds the scope this needs.");
    }
  });
  test("a changed version is told to open it again", () => {
    expect(refusalText(412, "Precondition failed")).toBe(
      "Precondition failed (412). It changed since you opened it: open it again, then repeat the change.",
    );
  });
  test("refused content is told to correct the file", () => {
    for (const status of [400, 415, 422]) {
      expect(refusalText(status, "Refused")).toBe(`Refused (${status}). Correct what was sent and try again.`);
    }
  });
  test("a body past the limit is told to send less", () => {
    expect(refusalText(413, "Too large")).toBe("Too large (413). Send a smaller file.");
  });
  test("a conflict is told to check the current state", () => {
    expect(refusalText(409, "Not deleted")).toBe("Not deleted (409). Reload the view and check its state before trying again.");
  });
  test("a rate limit is told to wait", () => {
    expect(refusalText(429, "Too many requests")).toBe("Too many requests (429). Wait a minute, then try again.");
  });
  test("a server failure is told to retry and whom to tell", () => {
    for (const status of [500, 503]) {
      expect(refusalText(status, "Failed")).toBe(
        `Failed (${status}). Try again; if it repeats, tell the server's operator.`,
      );
    }
  });
  test("a refusal with no readable problem shows the status alone", () => {
    expect(refusalText(418, undefined)).toBe("HTTP 418. Try again.");
    expect(refusalText(404, 7)).toBe("HTTP 404. Check the uuid or id: it may be deleted or belong to another tenant.");
  });
  test("no answer at all is told to check the connection", () => {
    expect(refusalText(0, undefined)).toBe("The server could not be reached. Check the connection and try again.");
  });
});

/** The cases the server's reveals are tested against (src/masked.rs). */
const REVEAL_CASES = JSON.parse(
  readFileSync(new URL("../../crates/vcon-server/tests/data/reveal-cases.json", import.meta.url), "utf8"),
);

test.describe("references to redacted strings in a reveal", () => {
  test("there are cases", () => {
    expect(REVEAL_CASES.length).toBeGreaterThan(3);
  });
  for (const { name, body, sections, links: linked, notes } of REVEAL_CASES) {
    test(`reveal case: ${name}`, () => {
      for (const [part, wanted] of Object.entries(sections)) {
        expect(section(body, part), part).toBe(wanted);
      }
      expect(
        links(body).map(({ where, url }) => [where, url]),
        "links",
      ).toEqual(linked);
      expect(redactionNotes(body), "notes").toEqual(notes);
    });
  }
  test("no part and no note shows an orig", () => {
    for (const { body, notes } of REVEAL_CASES) {
      for (const part of ["parties", "subject", "dialog", "analysis"]) {
        expect(section(body, part), part).not.toContain("ZZ-ORIG");
      }
      expect(notes.join("\n")).not.toContain("ZZ-ORIG");
    }
  });
  test("the notes name the first entries by ref and count the rest", () => {
    const entries = [];
    for (let ref = REDACTIONS_NAMED + 5; ref >= 1; ref -= 1) {
      entries.push({ ref });
    }
    const notes = redactionNotes(JSON.stringify({ vcon: "0.5.0", redacted_strings: entries }));
    expect(notes.length).toBe(REDACTIONS_NAMED + 2);
    expect(notes[0]).toContain(`Redacted strings: ${REDACTIONS_NAMED + 5}.`);
    expect(notes[1]).toBe("__REDACTED_REF_1 is [redacted UNSPECIFIED]");
    expect(notes[REDACTIONS_NAMED]).toBe(`__REDACTED_REF_${REDACTIONS_NAMED} is [redacted UNSPECIFIED]`);
    expect(notes.at(-1)).toBe("and 5 more");
  });
  test("a body that cannot be read in parts has no notes", () => {
    for (const text of ["", "not JSON", "[]", JSON.stringify({ ciphertext: "eA", redacted_strings: [{ ref: 1 }] })]) {
      expect(redactionNotes(text), text).toEqual([]);
    }
  });
  test("a member's name is not text of the conversation and is not rewritten", () => {
    const text = JSON.stringify({
      vcon: "0.5.0",
      parties: [{ __REDACTED_REF_1: "__REDACTED_REF_1", __proto__x: 1 }],
      redacted_strings: [{ ref: 1, type: "LOC_INFO" }],
    });
    expect(JSON.parse(section(text, "parties"))).toEqual([{ __REDACTED_REF_1: "[redacted LOC_INFO]", __proto__x: 1 }]);
  });
});

test.describe("sections", () => {
  const body = {
    subject: "Billing question",
    parties: [{ name: "Alice Example", tel: "+15555550123" }],
    dialog: [
      { type: "text", body: "hello there" },
      { type: "recording", encoding: "base64url", body: "QUJD".repeat(100), url: "https://media.example.com/a.wav" },
    ],
    analysis: [{ type: "transcript", body: "Alice: hello there" }],
    attachments: [{ url: "https://files.example.com/doc" }, { url: 7 }, "x"],
  };
  const text = JSON.stringify(body);

  test("the parties section is the parties and nothing else", () => {
    const shownText = section(text, "parties");
    expect(JSON.parse(shownText)).toEqual(body.parties);
    expect(shownText).not.toContain("hello there");
    expect(shownText).not.toContain("Billing");
  });
  test("the subject section is the subject alone", () => {
    expect(section(text, "subject")).toBe("Billing question");
  });
  test("the dialog section holds what was said and not the parties", () => {
    const shownText = section(text, "dialog");
    expect(shownText).toContain("hello there");
    expect(shownText).not.toContain("Alice Example");
  });
  test("the analysis section holds the transcript", () => {
    expect(section(text, "analysis")).toContain("Alice: hello there");
  });
  test("inline media is named by its size and not shown", () => {
    const shownText = section(text, "dialog");
    expect(shownText).not.toContain("QUJDQUJD");
    expect(shownText).toContain("400 characters of base64url, not shown");
  });
  test("a part the vCon does not have is shown as none", () => {
    for (const name of ["parties", "subject", "dialog", "analysis"]) {
      expect(section("{}", name), name).toBe("none");
    }
    expect(section('{"parties":[],"subject":""}', "parties")).toBe("none");
    expect(section('{"parties":[],"subject":""}', "subject")).toBe("none");
  });
  test("a signed vCon's sections come from its payload", () => {
    const signed = { payload: b64url(body), signatures: [{ protected: b64url({ alg: "RS256" }) }] };
    expect(section(JSON.stringify(signed), "subject")).toBe("Billing question");
  });
  test("a vCon that cannot be read has no sections", () => {
    expect(section("<html>", "parties")).toBeNull();
    expect(section("[1]", "dialog")).toBeNull();
    expect(section(JSON.stringify({ ciphertext: "eA" }), "subject")).toBeNull();
    expect(section(JSON.stringify({ payload: "%%", signatures: [] }), "subject")).toBeNull();
  });
  test("a section the console does not have is refused", () => {
    expect(section(text, "uuid")).toBeNull();
    expect(section(text, "__proto__")).toBeNull();
  });
  test("links are listed with where they are, as text", () => {
    expect(links(text)).toEqual([
      { where: "dialog 2", url: "https://media.example.com/a.wav" },
      { where: "attachment 1", url: "https://files.example.com/doc" },
    ]);
  });
  test("a link of any scheme is listed as the text it is", () => {
    const hostile = { dialog: [{ url: "javascript:alert(1)" }], analysis: [{ url: "data:text/html,<script>1</script>" }] };
    expect(links(JSON.stringify(hostile))).toEqual([
      { where: "dialog 1", url: "javascript:alert(1)" },
      { where: "analysis 1", url: "data:text/html,<script>1</script>" },
    ]);
  });
  test("a vCon with no links, or one that cannot be read, lists none", () => {
    expect(links("{}")).toEqual([]);
    expect(links("not json")).toEqual([]);
    expect(links(JSON.stringify({ ciphertext: "eA", dialog: [{ url: "https://x.example.com" }] }))).toEqual([]);
  });
});

test.describe("the display limit", () => {
  test("the limit is 2 MiB of characters", () => {
    expect(DISPLAY_LIMIT).toBe(2 * 1024 * 1024);
  });
  test("text within the limit is shown whole", () => {
    expect(shown("abc", 3)).toEqual({ text: "abc", left: 0 });
    expect(shown("", 3)).toEqual({ text: "", left: 0 });
  });
  test("text past the limit is cut at it and the rest counted", () => {
    expect(shown("abcdef", 4)).toEqual({ text: "abcd", left: 2 });
  });
  test("text is cut at the default limit when none is given", () => {
    const big = "x".repeat(DISPLAY_LIMIT + 5);
    const cut = shown(big);
    expect(cut.text).toHaveLength(DISPLAY_LIMIT);
    expect(cut.left).toBe(5);
  });
});

test.describe("the reveal marker", () => {
  test("a reveal of a part reads the path with that part as its marker", () => {
    for (const part of ["parties", "subject", "dialog", "analysis", "links", "all"]) {
      expect(format.revealPath("/vcons/0199e5c6-0d7a-7c11-8000-000000000001", part)).toBe(
        `/vcons/0199e5c6-0d7a-7c11-8000-000000000001?reveal=${part}`,
      );
    }
  });
  test("a read that reveals nothing is the path with no marker", () => {
    expect(format.revealPath("/vcons/0199e5c6-0d7a-7c11-8000-000000000001", null)).toBe(
      "/vcons/0199e5c6-0d7a-7c11-8000-000000000001",
    );
  });
  test("a part the server does not know is never sent as a marker", () => {
    for (const unknown of ["everything", "Parties", "", "all&x=1", "audio/1", "video"]) {
      expect(() => format.revealPath("/vcons/x", unknown), unknown).toThrow(RangeError);
    }
  });
  test("a path that already has a query or a fragment is never given a marker", () => {
    for (const path of ["/vcons/x?limit=1", "/vcons/x?", "/vcons/x#top", "/vcons/x?reveal=all"]) {
      expect(() => format.revealPath(path, "all"), path).toThrow(RangeError);
    }
  });
  test("the parts the console can name are the parts the server's description lists", () => {
    const description = JSON.parse(
      readFileSync(new URL("../../crates/vcon-server/openapi.json", import.meta.url), "utf8"),
    );
    expect(format.REVEAL_PARTS).toEqual(description.components.parameters.reveal.schema.enum);
  });
  test("the list of parts cannot be changed by the page that reads it", () => {
    expect(() => format.REVEAL_PARTS.push("everything")).toThrow(TypeError);
    expect(format.REVEAL_PARTS).toHaveLength(7);
  });
});

/** Bytes that start as a WAV file does: RIFF, a length, WAVE. */
function wav(extra = 8) {
  return Uint8Array.from([...Buffer.from("RIFF"), 36, 0, 0, 0, ...Buffer.from("WAVEfmt "), ...new Array(extra).fill(0)]);
}

/** Bytes that start as an MP3 with an ID3 tag does. */
function mp3() {
  return Uint8Array.from([...Buffer.from("ID3"), 4, 0, 0, 0, 0, 0, 0, 0xff, 0xfb, 0x90, 0x00]);
}

/** Bytes that start as an Ogg stream does, with `head` as its first packet. */
function ogg(head = "\x01vorbis") {
  const page = new Uint8Array(28 + head.length);
  page.set(Buffer.from("OggS"), 0);
  page.set(Buffer.from(head, "latin1"), 28);
  return page;
}

/** An Ogg stream that holds Opus. */
function opus() {
  return ogg("OpusHead");
}

/** A vCon, as text, whose dialogs are these. */
function withDialogs(...dialog) {
  return JSON.stringify({ uuid: "0199e5c6-0d7a-7c11-8000-000000000001", parties: [], dialog });
}

/** A recording dialog that holds `bytes` inline, declared as `mediatype`. */
function inline(bytes, mediatype = "audio/wav", encoding = "base64url") {
  const body = Buffer.from(bytes).toString(encoding === "base64" ? "base64" : "base64url");
  return { type: "recording", start: "2026-10-23T12:00:00Z", parties: [0], mediatype, encoding, body };
}

test.describe("recordings", () => {
  test("bytes that start as a WAV file does are audio/wav", () => {
    expect(format.audioSignature(wav())).toBe("audio/wav");
  });
  test("bytes that are markup, text or nothing are the signature of no audio", () => {
    for (const text of ["<svg xmlns='http://www.w3.org/2000/svg'><script>1</script></svg>", "<!doctype html><html>", "{}", "hello there, this is text", "RIFF", ""]) {
      expect(format.audioSignature(Uint8Array.from(Buffer.from(text))), text).toBeNull();
    }
  });
  test("bytes that start with an ID3 tag or an MPEG audio frame are audio/mpeg", () => {
    expect(format.audioSignature(mp3())).toBe("audio/mpeg");
    expect(format.audioSignature(Uint8Array.from([0xff, 0xfb, 0x90, 0x00, 0, 0]))).toBe("audio/mpeg");
    expect(format.audioSignature(Uint8Array.from([0xff, 0xf3, 0x48, 0xc4, 0, 0]))).toBe("audio/mpeg");
  });
  test("bytes that only look like the start of an MPEG frame are not audio", () => {
    const notFrames = {
      "a reserved layer": [0xff, 0xe1, 0x90, 0x00],
      "a reserved version": [0xff, 0xea, 0x90, 0x00],
      "a bit rate that does not exist": [0xff, 0xfb, 0xf0, 0x00],
      "a sample rate that does not exist": [0xff, 0xfb, 0x9c, 0x00],
      "UTF-16 text": [0xff, 0xfe, 0x3c, 0x00, 0x73, 0x00],
      "two bytes": [0xff, 0xfb],
    };
    for (const [what, bytes] of Object.entries(notFrames)) {
      expect(format.audioSignature(Uint8Array.from(bytes)), what).toBeNull();
    }
  });
  test("bytes that start as an Ogg stream does are audio/ogg", () => {
    expect(format.audioSignature(ogg())).toBe("audio/ogg");
  });
  test("an Ogg stream whose first packet is an Opus header is audio/opus", () => {
    expect(format.audioSignature(opus())).toBe("audio/opus");
  });
  test("a dialog's inline WAV recording is decoded to its bytes and its type", () => {
    const got = format.recording(withDialogs(inline(wav())), 0);
    expect(got.ok).toBe(true);
    expect(got.type).toBe("audio/wav");
    expect(Array.from(got.bytes)).toEqual(Array.from(wav()));
  });
  test("a recording declared as a type the console does not play is refused, and the reason names the type", () => {
    for (const type of ["image/svg+xml", "text/html", "video/mp4", "audio/aac", "audio/flac", "application/octet-stream"]) {
      expect(format.recording(withDialogs(inline(wav(), type)), 0), type).toEqual({
        ok: false,
        reason:
          `Dialog 1's recording is declared as ${type}, which the console does not play. ` +
          "It plays audio/wav, audio/mpeg, audio/ogg and audio/opus. Download the vCon to use the recording another way.",
      });
    }
  });
  test("a recording whose bytes are not what it is declared as is refused", () => {
    const svg = Buffer.from("<svg xmlns='http://www.w3.org/2000/svg' onload='alert(1)'/>");
    const html = Buffer.from("<!doctype html><script>alert(1)</script>");
    for (const [bytes, type] of [[svg, "audio/wav"], [html, "audio/mpeg"], [mp3(), "audio/wav"], [wav(), "audio/ogg"], [ogg(), "audio/mpeg"]]) {
      expect(format.recording(withDialogs(inline(bytes, type)), 0), type).toEqual({
        ok: false,
        reason:
          `Dialog 1's recording is declared as ${type}, but its bytes are not ${type}. ` +
          "The console does not play it. Download the vCon to examine the recording.",
      });
    }
  });
  test("Opus in an Ogg stream plays when it is declared as audio/ogg or as audio/opus", () => {
    expect(format.recording(withDialogs(inline(opus(), "audio/ogg")), 0).ok).toBe(true);
    expect(format.recording(withDialogs(inline(opus(), "audio/opus")), 0).ok).toBe(true);
    expect(format.recording(withDialogs(inline(ogg(), "audio/opus")), 0).ok).toBe(false);
  });
  test("a recording kept at a link outside the server is never played", () => {
    const linked = { type: "recording", mediatype: "audio/wav", url: "https://media.example.com/a.wav" };
    expect(format.recording(withDialogs(linked), 0)).toEqual({
      ok: false,
      reason: "Dialog 1's recording is at a link outside the server, which the console never loads.",
    });
  });
  test("a dialog with nothing inside it has no recording to play", () => {
    for (const dialog of [{ type: "recording", mediatype: "audio/wav" }, { type: "recording", mediatype: "audio/wav", encoding: "base64url", body: "" }, { type: "incomplete" }]) {
      expect(format.recording(withDialogs(dialog), 0)).toEqual({
        ok: false,
        reason: "Dialog 1 has no recording inside the vCon.",
      });
    }
  });
  test("a body that is not encoded as base64url or base64 is not a recording", () => {
    for (const encoding of ["none", "json", "hex", undefined, 7]) {
      const dialog = { ...inline(wav()), encoding };
      expect(format.recording(withDialogs(dialog), 0), String(encoding)).toEqual({
        ok: false,
        reason: "Dialog 1 holds text or data, not an encoded recording.",
      });
    }
  });
  test("a body that is not base64 cannot be decoded, and says so", () => {
    for (const body of ["****", "UklGR", "UklG RiQA", "UklGR=iQ"]) {
      const dialog = { ...inline(wav()), body };
      expect(format.recording(withDialogs(dialog), 0), body).toEqual({
        ok: false,
        reason: "Dialog 1's recording cannot be decoded: its body is not base64. Download the vCon to examine it.",
      });
    }
  });
  test("a recording larger than the limit is refused before it is decoded, with both sizes", () => {
    const big = inline(wav(100));
    const size = wav(100).length;
    expect(format.recording(withDialogs(big), 0, size - 1)).toEqual({
      ok: false,
      reason:
        `Dialog 1's recording is about ${size} bytes, and the console plays at most ${size - 1}. ` +
        "Download the vCon to hear it another way.",
    });
  });
  test("a recording of exactly the limit is played, and the limit is 100 MiB", () => {
    const size = wav(100).length;
    expect(format.recording(withDialogs(inline(wav(100))), 0, size).ok).toBe(true);
    expect(format.recording(withDialogs(inline(wav(100), "audio/wav", "base64")), 0, size).ok).toBe(true);
    expect(format.AUDIO_LIMIT).toBe(104857600);
  });
  test("a dialog the vCon does not have has no recording", () => {
    const text = withDialogs(inline(wav()), "not an object");
    for (const index of [2, -1, 0.5, "0", null, undefined, Number.NaN, 1]) {
      expect(format.recording(text, index), String(index)).toEqual({
        ok: false,
        reason: "The vCon has no such dialog to play.",
      });
    }
  });
  test("a vCon that cannot be read in parts has no recording the console can play", () => {
    const sealed = JSON.stringify({ protected: "eA", ciphertext: "Y2lwaGVy", iv: "aXY", tag: "dGFn" });
    for (const text of [sealed, "not json", "[]", "null"]) {
      expect(format.recording(text, 0), text).toEqual({
        ok: false,
        reason: "This vCon cannot be read in parts, so the console cannot play from it.",
      });
    }
  });
  test("a declared type is read without its case or its parameters", () => {
    for (const declared of ["Audio/WAV", "audio/wav; rate=8000", " audio/wav ", "AUDIO/WAV;codecs=1"]) {
      const got = format.recording(withDialogs(inline(wav(), declared)), 0);
      expect(got.ok, declared).toBe(true);
      expect(got.type, declared).toBe("audio/wav");
    }
  });
  test("a recording that does not say what type it is is refused", () => {
    for (const mediatype of [undefined, null, 7, "", " ", ";", {}]) {
      const dialog = { ...inline(wav()), mediatype };
      expect(format.recording(withDialogs(dialog), 0), String(mediatype)).toEqual({
        ok: false,
        reason: "Dialog 1's recording does not say what type it is, so the console does not play it. Download the vCon to examine it.",
      });
    }
  });
  test("a dialog that names its type the older way, as mimetype, is read the same", () => {
    const { mediatype, ...rest } = inline(mp3(), "audio/mpeg");
    const got = format.recording(withDialogs({ ...rest, mimetype: mediatype }), 0);
    expect(got.ok).toBe(true);
    expect(got.type).toBe("audio/mpeg");
    // When both are there, the current name is the one read.
    const both = format.recording(withDialogs({ ...rest, mimetype: "audio/mpeg", mediatype: "video/mp4" }), 0);
    expect(both.ok).toBe(false);
  });
  test("a long declared type is cut in the reason, and is text whatever it holds", () => {
    const hostile = `audio/<img src=x onerror=alert(1)>${"a".repeat(200)}`;
    const got = format.recording(withDialogs(inline(wav(), hostile)), 0);
    expect(got.ok).toBe(false);
    expect(got.reason).toContain(`is declared as ${hostile.slice(0, 80)}…, which the console does not play.`);
    expect(got.reason).not.toContain("a".repeat(100));
  });
});

/** The message the console hands the player: a recording, its type and a line naming it. */
function handOver(bytes = wav(), type = "audio/wav", label = "Dialog 1 of 0199e5c6-0d7a-7c11-8000-000000000001") {
  return { kind: "recording", type, label, bytes: bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) };
}

test.describe("what the player is handed", () => {
  test("a recording with its type and a line naming it is taken", () => {
    const got = format.handed(handOver());
    expect(got.type).toBe("audio/wav");
    expect(got.label).toBe("Dialog 1 of 0199e5c6-0d7a-7c11-8000-000000000001");
    expect(Array.from(new Uint8Array(got.bytes))).toEqual(Array.from(wav()));
  });
  test("a message that is not an object is not taken", () => {
    for (const data of [null, undefined, "recording", 7, true, [], [handOver()], () => handOver()]) {
      expect(format.handed(data), String(data)).toBeNull();
    }
  });
  test("a message of another kind is not taken", () => {
    for (const kind of [undefined, "", "player-ready", "Recording", "recording ", 1]) {
      expect(format.handed({ ...handOver(), kind }), String(kind)).toBeNull();
    }
  });
  test("bytes that are not one buffer of bytes are not taken", () => {
    for (const bytes of [wav(), Array.from(wav()), "UklGRg", undefined, null, { byteLength: 20 }, new Blob([wav()])]) {
      expect(format.handed({ ...handOver(), bytes }), Object.prototype.toString.call(bytes)).toBeNull();
    }
  });
  test("a recording with no bytes, or more than the limit, is not taken", () => {
    expect(format.handed({ ...handOver(), bytes: new ArrayBuffer(0) })).toBeNull();
    expect(format.handed(handOver(wav(100)), wav(100).length - 1)).toBeNull();
    expect(format.handed(handOver(wav(100)), wav(100).length)).not.toBeNull();
  });
  test("a recording of a type the console does not play is not taken", () => {
    for (const type of ["image/svg+xml", "text/html", "video/mp4", "audio/x-wav", "AUDIO/WAV", "audio/wav; x=1", "", undefined, 7]) {
      expect(format.handed({ ...handOver(), type }), String(type)).toBeNull();
    }
  });
  test("bytes that are not the type they are handed over as are not taken", () => {
    const svg = Uint8Array.from(Buffer.from("<svg xmlns='http://www.w3.org/2000/svg' onload='alert(1)'/>"));
    const html = Uint8Array.from(Buffer.from("<!doctype html><script>alert(1)</script>"));
    expect(format.handed(handOver(svg, "audio/wav"))).toBeNull();
    expect(format.handed(handOver(html, "audio/mpeg"))).toBeNull();
    expect(format.handed(handOver(mp3(), "audio/wav"))).toBeNull();
    expect(format.handed(handOver(mp3(), "audio/mpeg"))).not.toBeNull();
  });
  test("a line naming the recording must be text of 1 to 200 characters, and is kept as it is", () => {
    for (const label of [undefined, null, 7, "", "x".repeat(201), ["Dialog 1"]]) {
      expect(format.handed({ ...handOver(), label }), String(label).slice(0, 20)).toBeNull();
    }
    expect(format.handed({ ...handOver(), label: "x".repeat(200) })).not.toBeNull();
    const markup = "<img src=x onerror=alert(1)>";
    expect(format.handed({ ...handOver(), label: markup }).label).toBe(markup);
  });
  test("what the console hands over for a recording is what the player takes", () => {
    const found = format.recording(withDialogs(inline(mp3(), "audio/mpeg"), inline(wav())), 1);
    const message = format.handOver(found, "0199e5c6-0d7a-7c11-8000-000000000001", 1);
    expect(Object.keys(message).sort()).toEqual(["bytes", "kind", "label", "type"]);
    const taken = format.handed(message);
    expect(taken.type).toBe("audio/wav");
    expect(taken.label).toBe("Dialog 2 of 0199e5c6-0d7a-7c11-8000-000000000001, audio/wav");
    expect(Array.from(new Uint8Array(taken.bytes))).toEqual(Array.from(wav()));
  });
});

test.describe("whose message is taken", () => {
  const origin = "https://vcon.example.com";
  const console_ = { name: "the console's window" };

  test("a message from the expected window on this origin is taken", () => {
    expect(format.accepts({ origin, source: console_ }, console_, origin)).toBe(true);
  });
  test("a message from another origin is not taken, however close its name", () => {
    for (const other of ["https://vcon.example.com:8443", "http://vcon.example.com", "https://vcon.example.com.evil.example", "https://evil.example", "null", ""]) {
      expect(format.accepts({ origin: other, source: console_ }, console_, origin), other).toBe(false);
    }
  });
  test("a message from another window on this origin is not taken", () => {
    expect(format.accepts({ origin, source: { name: "another tab" } }, console_, origin)).toBe(false);
    expect(format.accepts({ origin, source: null }, console_, origin)).toBe(false);
  });
  test("a page with no window to hear from takes no message, one with no source too", () => {
    expect(format.accepts({ origin, source: null }, null, origin)).toBe(false);
    expect(format.accepts({ origin, source: undefined }, undefined, origin)).toBe(false);
  });
});

test.describe("other names for the audio types", () => {
  /** Each other name the console knows, what it is a name for, and bytes of that type. */
  const ALIASES = [
    ["audio/x-wav", "audio/wav", wav],
    ["audio/wave", "audio/wav", wav],
    ["audio/vnd.wave", "audio/wav", wav],
    ["audio/x-mp3", "audio/mpeg", mp3],
    ["audio/mp3", "audio/mpeg", mp3],
    ["audio/x-ogg", "audio/ogg", ogg],
  ];

  for (const [alias, type, bytes] of ALIASES) {
    test(`a recording declared as ${alias} plays as ${type}`, () => {
      const got = format.recording(withDialogs(inline(bytes(), alias)), 0);
      expect(got.ok).toBe(true);
      expect(got.type).toBe(type);
      expect(Array.from(got.bytes)).toEqual(Array.from(bytes()));
    });
  }
  test("a recording under another name whose bytes are not that type is refused, and the reason gives both names", () => {
    const svg = Uint8Array.from(Buffer.from("<svg xmlns='http://www.w3.org/2000/svg' onload='alert(1)'/>"));
    for (const [alias, type, bytes] of [["audio/x-wav", "audio/wav", mp3()], ["audio/x-mp3", "audio/mpeg", svg], ["audio/mp3", "audio/mpeg", wav()], ["audio/x-ogg", "audio/ogg", mp3()], ["audio/vnd.wave", "audio/wav", svg]]) {
      expect(format.recording(withDialogs(inline(bytes, alias)), 0), alias).toEqual({
        ok: false,
        reason:
          `Dialog 1's recording is declared as ${alias}, but its bytes are not ${type}. ` +
          "The console does not play it. Download the vCon to examine the recording.",
      });
    }
  });
  test("a name the console does not know is refused, an x- name too", () => {
    for (const type of ["audio/x-aiff", "audio/x-ms-wma", "audio/x-flac", "audio/basic", "audio/x-wave", "audio/x-mpeg", "audio/mpeg3", "application/ogg", "video/ogg", "audio/x-pn-realaudio"]) {
      const got = format.recording(withDialogs(inline(wav(), type)), 0);
      expect(got.ok, type).toBe(false);
      expect(got.reason, type).toContain(`is declared as ${type}, which the console does not play.`);
    }
  });
  test("the table of other names maps each to a type the console plays, and names none of those types", () => {
    const table = Object.entries(format.AUDIO_ALIASES);
    expect(table.map(([alias]) => alias).sort()).toEqual(ALIASES.map(([alias]) => alias).sort());
    for (const [alias, type] of table) {
      expect(format.AUDIO_TYPES, alias).toContain(type);
      expect(format.AUDIO_TYPES, alias).not.toContain(alias);
      expect(alias, alias).toBe(alias.toLowerCase());
    }
    expect(Object.isFrozen(format.AUDIO_ALIASES)).toBe(true);
  });
  test("a declared type that is the name of something every object has is not another name for audio", () => {
    for (const type of ["constructor", "tostring", "__proto__", "hasownproperty", "valueof"]) {
      const got = format.recording(withDialogs(inline(wav(), type)), 0);
      expect(got.ok, type).toBe(false);
      expect(got.reason, type).toContain(`is declared as ${type}, which the console does not play.`);
    }
  });
  test("another name is read without its case, and with its parameters set aside", () => {
    for (const declared of ["Audio/X-WAV; codecs=1", "AUDIO/X-WAV", "audio/x-wav;rate=8000", " audio/x-wav ; a=b ; c=d", 'audio/x-wav; note="a;b"', "audio/X-Wav\t;x=1"]) {
      const got = format.recording(withDialogs(inline(wav(), declared)), 0);
      expect(got.ok, declared).toBe(true);
      expect(got.type, declared).toBe("audio/wav");
    }
  });
  test("a declared type that is not written as a media type is refused", () => {
    for (const declared of ["audio/x-wav extra", "audio / x-wav", "audio/x-wav/x", "/x-wav", "audio/", "x-wav", "audio/x-wav,audio/wav", '"audio/x-wav"']) {
      expect(format.recording(withDialogs(inline(wav(), declared)), 0).ok, declared).toBe(false);
    }
  });
  test("the IETF example's recording dialog, with the recording inside it, plays as audio/mpeg", () => {
    const example = JSON.parse(readFileSync(new URL("../../crates/vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon", import.meta.url), "utf8"));
    expect(example.dialog[0].mediatype).toBe("audio/x-mp3");
    const { url, content_hash: hash, ...dialog } = example.dialog[0];
    expect(typeof url).toBe("string");
    example.dialog[0] = { ...dialog, encoding: "base64url", body: Buffer.from(mp3()).toString("base64url") };
    const text = JSON.stringify(example);
    const got = format.recording(text, 0);
    expect(got.ok).toBe(true);
    expect(got.type).toBe("audio/mpeg");
  });
  test("the IETF example as published keeps its recording at a link, which is never played", () => {
    const text = readFileSync(new URL("../../crates/vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon", import.meta.url), "utf8");
    expect(format.recording(text, 0)).toEqual({
      ok: false,
      reason: "Dialog 1's recording is at a link outside the server, which the console never loads.",
    });
  });
  test("what is handed to the player names the type played, and the player takes no other name", () => {
    const found = format.recording(withDialogs(inline(mp3(), "audio/x-mp3")), 0);
    const message = format.handOver(found, "0199e5c6-0d7a-7c11-8000-000000000001", 0);
    expect(message.type).toBe("audio/mpeg");
    expect(message.label).toBe("Dialog 1 of 0199e5c6-0d7a-7c11-8000-000000000001, audio/mpeg");
    expect(format.handed(message)).not.toBeNull();
    expect(format.handed({ ...message, type: "audio/x-mp3" })).toBeNull();
    expect(format.handed({ ...message, type: "audio/mp3" })).toBeNull();
  });
});

test.describe("consent", () => {
  const type = (name) => `https://vcon-server.com/problems/${name}`;
  test("each refusal under consent says what rule refused and what to do", () => {
    const said = (name, status) => refusalText(status, "Title", type(name));
    expect(said("purpose-required", 400)).toContain("requires a purpose");
    expect(said("consent-required", 403)).toContain("No consent is in force");
    expect(said("purpose-not-allowed", 403)).toContain("does not list this purpose");
    expect(said("consent-scope", 403)).toContain("allows a summary only");
    for (const name of ["consent-required", "purpose-not-allowed", "consent-scope"]) {
      expect(said(name, 403), name).not.toContain("holds the scope this needs");
    }
  });
  test("a refusal that is not one of them keeps the advice of its status", () => {
    for (const name of ["forbidden", "constructor", "toString", "purpose-required-not"]) {
      expect(refusalText(403, "Forbidden", type(name))).toBe(
        "Forbidden (403). Sign in with a key that holds the scope this needs.",
      );
    }
  });
  test("only a missing or unlisted purpose is asked for again", () => {
    expect(purposeAsked(type("purpose-required"))).toBe(true);
    expect(purposeAsked(type("purpose-not-allowed"))).toBe(true);
    for (const other of [type("consent-required"), type("consent-scope"), type("forbidden"), undefined, null, 7]) {
      expect(purposeAsked(other), String(other)).toBe(false);
    }
  });
  test("a purpose is one token of 1 to 64 characters, as the server's header takes it", () => {
    for (const good of ["support", "a", "billing.v2", "a_b-c", "x".repeat(64)]) {
      expect(isPurpose(good), good).toBe(true);
    }
    for (const bad of ["", "Support", "two words", "x".repeat(65), "tab\t", "é", null, 7]) {
      expect(isPurpose(bad), String(bad)).toBe(false);
    }
  });
  test("a record is shown with its state at the time given", () => {
    const record = { purposes: ["support", "qa"], scope: "summary", expires_at: "2030-01-02T03:04:05Z", granted_by: "caller" };
    const rows = (now, extra = {}) => Object.fromEntries(consentRows({ ...record, ...extra }, new Date(now)));
    expect(rows("2026-11-10T00:00:00Z")).toEqual({
      state: "in force",
      purposes: "support, qa",
      scope: "summary (the masked view only)",
      expires: "2030-01-02 03:04:05 UTC+00:00",
      "granted by": "caller",
    });
    expect(rows("2031-01-01T00:00:00Z").state).toBe("expired 2030-01-02 03:04:05 UTC+00:00");
    expect(rows("2026-11-10T00:00:00Z", { revoked_at: "2026-11-09T01:02:03Z" }).state).toBe(
      "revoked 2026-11-09 01:02:03 UTC+00:00",
    );
    expect(rows("2026-11-10T00:00:00Z", { scope: "full" }).scope).toBe("full");
  });
  test("anything but a record has no rows", () => {
    for (const none of [null, undefined, [], "text", 7]) {
      expect(consentRows(none, new Date()), String(none)).toEqual([]);
    }
  });
});
