+++
title = "What a vCon is"
description = "The format in one example: a small conversation as a vCon, explained line by line, what signed and encrypted mean, and what the server adds."
weight = 49

[extra]
group = "concepts"
+++

A vCon is one JSON file that holds one conversation: who took part, what was said or
written, and what was made of it later. It exists so that a telephone system, a program
that writes transcripts and an archive of different makers can hand the same file to
each other.

## One vCon, line by line

A customer sends one text message to a shop:

```json
{
  "vcon": "0.5.0",
  "uuid": "01a2b7e8-bb00-83a7-bb82-041452eb905f",
  "created_at": "2026-12-27T14:30:12Z",
  "parties": [{"tel": "+15555550101"}, {"mailto": "help@example.com"}],
  "sessions": [{"start": "2026-12-27T14:28:05Z", "parties": [0, 1], "dialog": [0]}],
  "dialog": [
    {"type": "text", "start": "2026-12-27T14:28:05Z", "parties": 0,
     "mediatype": "text/plain", "encoding": "none", "body": "Has my order been sent?"}
  ]
}
```

| Part | What it says here |
|---|---|
| `vcon` | The version of the format. `0.5.0` is the newest |
| `uuid` | The name of this vCon. The program that makes the vCon chooses it, and no other vCon has the same |
| `created_at` | When the file was made. The conversation itself can be older |
| `parties` | Who took part: the customer with a telephone number, the shop with an email address |
| `sessions` | One connection, such as one call: when it began, who was in it, what belongs to it |
| `dialog` | What was said or written: here one text message, from the first party |

**Numbers point into the lists, and counting starts at 0.** `"parties": 0` in the message
means the first entry of `parties`, which is the customer.

You can store exactly this file: see [store your first vCon](@/docs/first-vcon.md).

## What else a vCon can hold

| Part | What it is for |
|---|---|
| A recording | An entry of `dialog` with the type `recording`. The sound is in the file itself, or the entry has the address of the sound file and a checksum of it |
| `analysis` | What a program made of the conversation: a transcript, a summary, a rating |
| `attachments` | Files that belong to it, such as an order form or a record of [consent](@/docs/glossary.md#consent-record) |
| `subject` | What it is about, in a few words |
| `name` of a party | The person's name. The format advises to say in `validation` how the name was checked |

The whole format is in the
[draft of the IETF](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/), the
group that also writes the standards for email and the web. It is still a draft, so it
can change. [Storing vCons](@/docs/storing-vcons.md) lists every rule that the server
checks.

## Plain, signed, encrypted

A vCon comes in one of three forms. The server takes all three.

| Form | What it does | What the server can do with it |
|---|---|---|
| Plain | The JSON as above | Check it, search it, show parts of it |
| [Signed](@/docs/glossary.md#signed-vcon) | The same, packed together with a signature. A reader can see who made it, and that nobody changed it | The same. The signature stays good, because the server never changes a byte |
| [Encrypted](@/docs/glossary.md#encrypted-vcon) | Closed by its maker. Only somebody with the right key can read it | Keep it. The server cannot look inside |

**You do not have to encrypt a vCon to keep it safe here.** The server encrypts everything
that it stores. An encrypted vCon is for the case that the people who run the server must
not be able to read it either.

## What the server adds

A folder of JSON files can hold vCons too. vcon-server adds what such a folder lacks:

- **Who may read:** each program and person has a key of its own, and each key can do only
  what you allow. See [use keys and scopes](@/docs/keys-and-scopes.md).
- **Encryption on the disk:** a stolen disk or a copy of the files shows nobody a
  conversation. See [security](@/docs/security.md).
- **A real end:** a deleted vCon is hidden at once, and erased when the time that you set
  is over. A [legal hold](@/docs/glossary.md#legal-hold) keeps one for as long as a court needs it. See
  [retention and legal holds](@/docs/retention-and-holds.md).
- **A record:** each request is written into an [audit log](@/docs/glossary.md#audit-log),
  refused ones too.

The server does not record calls and does not write transcripts. Other programs do that and
send it the result.

## Next

- [Install](@/docs/install.md) the server, or, if it runs already,
  [store your first vCon](@/docs/first-vcon.md).
- [Send vCons from a program](@/docs/producers.md).
- [The glossary](@/docs/glossary.md) for every other word.
