+++
title = "Recording and data-protection law"
description = "What the law asks of whoever records conversations and keeps them: the questions an operator must answer, the recording and data-protection rules of each jurisdiction with their sources, the sector rules, and which features of vcon-server relate to each duty. Not legal advice."
weight = 62

[extra]
group = "concepts"
+++

**This page is not legal advice.** It lists rules that apply to recording
conversations and to keeping the recordings, the transcripts and the
personal data in them, and it links the text of each rule. Laws change,
courts read them differently, and which of them apply depends on who you
are, where you are and where each party to a conversation is. Ask a lawyer
who knows your case before you record or store anything.

Last reviewed: 2026-12-18.

## What this page is, and is not

A vCon holds a conversation: its parties, a recording or a transcript, and
what was learned from it. vcon-server stores what it is sent. It does not
know where a conversation took place, whether its parties agreed to be
recorded, or how long you may keep it.

**Whoever operates vcon-server is responsible for determining that
capturing and storing their conversations is lawful.** That is true whether
you record the calls yourself or receive vCons that someone else recorded.

The server says so itself: each start logs a warning that names this page,
until its configuration sets
[`recording_law.acknowledged`](@/docs/configuration.md#recording-law). That
setting records that you have read the warning. It does not make a
recording lawful.

This page is:

- a list of the questions to answer before you record and store;
- for each jurisdiction and sector below, what the cited text requires, in
  one or two sentences, with a link to the text;
- a list of the server's features that relate to each duty.

This page is not:

- a statement that anything is lawful, or that a setting makes it so. An
  entry says what the cited text requires. It does not say what the courts
  have made of it, and it leaves out the exceptions unless it names them;
- complete. [Not covered here](#not-covered-here) names what it leaves
  out, and a jurisdiction that is not named is not covered;
- current after its review date. Each source was opened and read on the
  date under [how the sources were checked](#how-the-sources-were-checked).
  Follow the link and read the text as it stands today.

## The questions to answer first

Answer each of these, in writing, for each kind of conversation you store:

- **Whose conversations are these?** Customers, patients, employees,
  members of the public, children. Different rules apply to each.
- **Where is each party?** A call between two places can fall under the
  law of both. A party's location, not yours alone, decides which rules
  on recording and which data-protection law apply.
- **Who must consent, and who must be told?** Some laws need the consent
  of one party, some of every party, and some need a notice at the start
  of the call. Find out which, and whether a notice alone is enough.
- **Can you prove the consent or the notice?** Keep the evidence: the
  announcement that was played, the form that was signed, the time.
- **What is your lawful basis for keeping it?** Several laws allow
  processing only on a basis they list, and consent is only one of them.
- **What is it for?** Name the purposes. Several laws refuse a use beyond
  the purposes the person was told of.
- **How long may you keep it, and how long must you?** Some rules set a
  limit, and some set a minimum. Set a retention period for each kind of
  conversation, and write down why.
- **How will you answer a request for access or erasure?** Know how you
  find one person's conversations, who answers, and by when.
- **Does it leave the country?** A store, a bucket or a backup in another
  country is a transfer under several laws.
- **Does it hold special categories of data?** Health information,
  payment-card numbers and other data named by a law need more, or must
  not be kept at all.
- **Will anyone make a voiceprint from it?** A voiceprint used to
  identify a person is biometric data under several laws, with rules of
  its own.
- **Are the recorded people your employees?** Employee monitoring has
  rules of its own in many places.
- **What happens under a legal hold?** A court order or a dispute can
  require you to keep what a retention limit or an erasure request would
  have you destroy.

## By jurisdiction

Each entry has up to two parts. **Recording** is the rule on capturing or
intercepting a conversation. **Keeping** is the data-protection law that
governs the stored recording, transcript and personal data. An entry with
one part means the other was not reviewed, not that there is no rule.

### United States: federal law

**Recording.** The Wiretap Act,
[18 U.S.C. § 2511](https://www.govinfo.gov/content/pkg/USCODE-2023-title18/html/USCODE-2023-title18-partI-chap119-sec2511.htm):

- Subsections (1)(a) and (4)(a): whoever intentionally intercepts a wire,
  oral or electronic communication, except as the chapter provides, is
  fined or imprisoned for not more than five years, or both.
- Subsection (2)(d): it is not unlawful for a person not acting under
  color of law to intercept where that person is a party to the
  communication, or one of the parties has given prior consent, unless
  the interception is for the purpose of committing a criminal or
  tortious act.
- Subsection (2)(a)(i): an officer, employee or agent of a provider may
  intercept in the normal course of employment while engaged in an
  activity necessary to rendering the service or to protecting the
  provider's rights or property. A provider of wire communication service
  to the public may not use service observing or random monitoring except
  for mechanical or service quality control checks.

The Federal Communications Commission has no rule in force on recording
calls. 47 CFR 64.501, which asked for the consent of all parties, a
recorded notification or a beep tone, was removed with effect from 20
November 2017
([82 FR 48774](https://www.govinfo.gov/content/pkg/FR-2017-10-20/html/2017-22770.htm),
amendment 20). The Commission's
[consumer guide](https://www.fcc.gov/consumers/guides/recording-telephone-conversations)
says: "The FCC has no rules regarding recording of telephone conversations
by individuals, but some state laws prohibit this practice."

The Telephone Consumer Protection Act,
[47 U.S.C. § 227](https://www.govinfo.gov/content/pkg/USCODE-2023-title47/html/USCODE-2023-title47-chap5-subchapII-partI-sec227.htm),
restricts making calls with an automatic dialing system or an artificial
or prerecorded voice without the called party's prior express consent
(subsection (b)(1)(A)). It has no rule on recording a call.

**Keeping.** No general federal privacy statute was reviewed. See the
states below and the [sector rules](#sector-rules).

### United States: states whose statute asks for more than one party's consent

**Recording.** The text of each of these statutes asks for more than one
party's consent, or for notice to every party. California, Illinois and
Washington have entries of their own below.

- Connecticut,
  [General Statutes § 52-570d(a)](https://www.cga.ct.gov/current/pub/chap_925.htm#sec_52-570d):
  no person may record an oral private telephonic communication unless
  all parties consent, in writing or at the start of the recording, or a
  verbal notification is recorded at the beginning, or an automatic tone
  repeats about every fifteen seconds. The remedy is a civil action, and
  the section lists exceptions.
- Florida,
  [Statutes § 934.03](https://www.leg.state.fl.us/statutes/index.cfm?App_mode=Display_Statute&URL=0900-0999/0934/Sections/0934.03.html):
  intentionally intercepting a wire, oral or electronic communication is
  prohibited (subsection (1)(a)); it is lawful when all of the parties
  have given prior consent (subsection (2)(d)).
- Maryland,
  [Courts and Judicial Proceedings § 10-402(c)(3)](https://mgaleg.maryland.gov/mgawebsite/Laws/StatuteText?article=gcj&section=10-402&enactments=false):
  it is lawful to intercept where the person is a party to the
  communication and all of the parties have given prior consent, unless
  the purpose is a criminal or tortious act.
- Massachusetts,
  [General Laws chapter 272, § 99](https://malegislature.gov/Laws/GeneralLaws/PartIV/TitleI/Chapter272/Section99):
  "interception" means to secretly hear or secretly record a wire or oral
  communication by anyone other than a person given prior authority by
  all parties (B(4)); willfully committing one is punished by fine or
  imprisonment (C(1)).
- Michigan,
  [MCL 750.539c](https://www.legislature.mi.gov/Laws/MCL?objectName=mcl-750-539c):
  a person, present or not, who willfully uses any device to eavesdrop on
  a private conversation without the consent of all parties is guilty of
  a felony.
- Montana,
  [Code Annotated § 45-8-213](https://mca.legmt.gov/bills/mca/title_0450/chapter_0080/part_0020/section_0130/0450-0080-0020-0130.html):
  recording a conversation with a hidden device without the knowledge of
  all parties is an offense (subsection (1)(c)); it does not apply to
  persons given warning of the recording (subsection (2)(a)(iii)).
- Nevada,
  [NRS 200.620(1)](https://www.leg.state.nv.us/nrs/nrs-200.html#NRS200Sec620):
  intercepting a wire communication is unlawful unless one party gave
  prior consent and an emergency makes a court order impractical, and a
  court then ratifies it.
- New Hampshire,
  [RSA 570-A:2](https://gc.nh.gov/rsa/html/LVIII/570-A/570-A-2.htm):
  intercepting a telecommunication or oral communication without the
  consent of all parties is a class B felony (I); it is a misdemeanor
  when done by a party or with one party's consent (I-a).
- Oregon,
  [ORS 165.540](https://www.oregonlegislature.gov/bills_laws/ors/ors165.html):
  a person may not obtain a telecommunication they are not a participant
  in unless at least one participant consents (subsection (1)(a)), and
  may not obtain a conversation unless all participants are specifically
  informed (subsection (1)(c)).
- Pennsylvania, Consolidated Statutes, Title 18,
  [§ 5703](https://www.legis.state.pa.us/WU01/LI/LI/CT/HTM/18/00.057.003.000..HTM)
  and
  [§ 5704](https://www.legis.state.pa.us/WU01/LI/LI/CT/HTM/18/00.057.004.000..HTM):
  intentionally intercepting a wire, electronic or oral communication is
  a felony of the third degree (§ 5703(1)); it is not unlawful where all
  parties have given prior consent (§ 5704(4)).

Two statutes that were read follow the one-party rule. They are examples,
not a list:

- Delaware,
  [Code Title 11, § 2402(c)(4)](https://delcode.delaware.gov/title11/c024/sc01/index.html):
  it is lawful to intercept where the person is a party or one of the
  parties has given prior consent, unless the purpose is a criminal or
  tortious act.
- New York,
  [Penal Law § 250.00](https://www.nysenate.gov/legislation/laws/PEN/250.00):
  "wiretapping" is overhearing or recording a telephonic communication by
  someone other than a sender or receiver, without the consent of either
  (subsection (1)); eavesdropping is a class E felony (§ 250.05).

No other state's statute was read, and this page does not count the
states of either kind.

### United States: California

**Recording.**
[Penal Code § 632](https://leginfo.legislature.ca.gov/faces/codes_displaySection.xhtml?lawCode=PEN&sectionNum=632):
recording a "confidential communication" by telephone without the consent
of all parties is punished by fine or imprisonment (subdivision (a)). A
confidential communication is one carried on in circumstances that
reasonably indicate a party wants it confined to the parties (subdivision
(c)).

**Keeping.** The California Consumer Privacy Act of 2018, as amended
(Civil Code sections 1798.100 and after), in the
[California Privacy Protection Agency's copy of the statute](https://cppa.ca.gov/regulations/pdf/ccpa_statute.pdf):

- Section 1798.100(a)(3): a business states how long it intends to keep
  each category of personal information, or the criteria that decide it,
  and keeps none longer than is reasonably necessary for the disclosed
  purpose.
- [Section 1798.105](https://leginfo.legislature.ca.gov/faces/codes_displaySection.xhtml?lawCode=CIV&sectionNum=1798.105):
  a consumer may ask a business to delete personal information collected
  from them; the business deletes it and tells its service providers and
  contractors to delete it. Subdivision (d) lists when it need not, a
  legal obligation among them.
- [Section 1798.110](https://leginfo.legislature.ca.gov/faces/codes_displaySection.xhtml?lawCode=CIV&sectionNum=1798.110):
  a consumer may ask a business to disclose the personal information it
  has collected about them.
- Section 1798.140(c): "biometric information" includes voice recordings
  from which an identifier template, such as a voiceprint, can be
  extracted.

### United States: Illinois

**Recording.** The Criminal Code,
[720 ILCS 5/14-2](https://www.ilga.gov/Documents/legislation/ilcs/documents/072000050K14-2.htm),
subsection (a)(1) to (3): a person commits eavesdropping by using an
eavesdropping device surreptitiously to overhear, transmit or record a
private conversation, or by surreptitiously intercepting, recording or
transcribing a private electronic communication, without the consent of
all parties.

**Keeping.** The
[Biometric Information Privacy Act, 740 ILCS 14](https://www.ilga.gov/Legislation/ILCS/Articles?ActID=3004&ChapterID=57):

- Section 10: a voiceprint is a "biometric identifier".
- Section 15(a): a private entity that holds biometric identifiers has a
  written policy, available to the public, with a retention schedule, and
  destroys them when the purpose for collecting them is satisfied or
  within 3 years of the person's last interaction with it, whichever is
  first.
- Section 15(b): before it collects one, it tells the person in writing
  that it is collected or stored, for what purpose and for how long, and
  receives a written release.
- Section 20: a person aggrieved by a violation may sue.

### United States: Texas

**Recording.** Not reviewed.

**Keeping.**
[Business and Commerce Code section 503.001](https://statutes.capitol.texas.gov/Docs/BC/htm/BC.503.htm):
a voiceprint is a "biometric identifier". A person may not capture one for
a commercial purpose unless the person first informs the individual and
receives consent. It is destroyed within a reasonable time, and not later
than one year after the purpose for collecting it expires. The attorney
general may recover a civil penalty of up to $25,000 for each violation.

### United States: Washington

**Recording.**
[RCW 9.73.030](https://app.leg.wa.gov/RCW/default.aspx?cite=9.73.030):
intercepting or recording a private communication transmitted by
telephone is unlawful without first obtaining the consent of all
participants (subsection (1)(a)). Consent is considered obtained when one
party announces the recording to all the others, and the announcement is
itself recorded (subsection (3)).

**Keeping.**
[Chapter 19.375 RCW](https://app.leg.wa.gov/RCW/default.aspx?cite=19.375):
a voiceprint is a "biometric identifier", but an audio recording, and
data generated from it, is not (19.375.010). A person may not enroll a
biometric identifier in a database for a commercial purpose without first
providing notice, obtaining consent, or providing a way to prevent its
later commercial use, and may keep it no longer than is reasonably
necessary (19.375.020).

### Canada

**Recording.** The Criminal Code:

- [Section 184](https://laws-lois.justice.gc.ca/eng/acts/C-46/section-184.html):
  knowingly intercepting a private communication with a device is an
  indictable offense, with up to five years' imprisonment, or an offense
  punishable on summary conviction (subsection (1)). It does not apply to
  a person who has the express or implied
  consent of the originator or of the intended recipient (subsection
  (2)(a)); to a communication service provider that intercepts as
  necessary to provide the service, for quality control checks or to
  protect its rights or property (subsection (2)(c)); or to a person in
  control of a computer system who manages its quality of service or
  protects it (subsection (2)(e)).
- [Section 183.1](https://laws-lois.justice.gc.ca/eng/acts/C-46/section-183.1.html):
  where a private communication has more than one originator or intended
  recipient, consent by any one of them is sufficient.

The Office of the Privacy Commissioner's guidance under the Act below,
[Recording of Customer Telephone Calls](https://www.priv.gc.ca/en/privacy-topics/surveillance/02_05_d_14),
says an organization must inform the customer that the call is recorded,
state the purpose and obtain consent, and that express consent may be
required for voiceprints.

**Keeping.** The
[Personal Information Protection and Electronic Documents Act](https://laws-lois.justice.gc.ca/eng/acts/P-8.6/FullText.html),
Schedule 1:

- Clause 4.2: the purposes are identified at or before the time of
  collection.
- Clause 4.3: the knowledge and consent of the individual are required
  for collection, use or disclosure, "except where inappropriate"; the
  individual may withdraw consent (4.3.8).
- Clause 4.5: personal information is kept only as long as necessary for
  those purposes; what is no longer required should be destroyed, erased
  or made anonymous (4.5.3).
- Clause 4.9 and section 8(3): on request, an individual is told of the
  existence, use and disclosure of their personal information and given
  access to it, not later than thirty days after the request.

### European Union

**Recording.** The ePrivacy Directive,
[Directive 2002/58/EC](https://eur-lex.europa.eu/eli/dir/2002/58/oj),
Article 5: Member States prohibit listening, tapping, storage or other
interception of communications by persons other than users without the
consent of the users concerned, except when legally authorized (paragraph
1). That does not affect legally authorized recording in the course of
lawful business practice to give evidence of a commercial transaction
(paragraph 2); recital 23 adds that the parties should be informed, before
the recording, of the recording, its purpose and how long it is stored.
Under Article 15(1) a Member State may restrict those rights by law only
as a necessary, appropriate and proportionate measure for national
security, defense, public security, or the prevention, investigation,
detection and prosecution of crime or of unauthorized use of the
communication system. The European Electronic Communications Code,
[Directive (EU) 2018/1972](https://eur-lex.europa.eu/eli/dir/2018/1972/oj),
counts an interpersonal communications service as an electronic
communications service (Article 2(4) and (5)), and has references to the
directives it repealed, whose definitions the ePrivacy Directive uses,
read as references to the Code (Article 125). A directive binds through
each Member State's law; twelve are below.

**Keeping.** The General Data Protection Regulation,
[Regulation (EU) 2016/679](https://eur-lex.europa.eu/eli/reg/2016/679/oj):

- Article 3: it applies to processing in the context of an establishment
  in the Union, and to a controller or processor outside the Union that
  offers goods or services to people in the Union or monitors what they
  do there.
- Article 5(1)(b), (c) and (e): personal data is collected for specified,
  explicit and legitimate purposes and not processed further in a way
  incompatible with them ("purpose limitation"); it is adequate, relevant
  and limited to what those purposes need; and it is kept in a form that
  identifies people for no longer than the purposes need ("storage
  limitation").
- Article 6(1): processing is lawful only if at least one of six bases
  applies: the person's consent, a contract with the person, a legal
  obligation, vital interests, a public task, or legitimate interests
  that the person's interests and rights do not override.
- Article 7: where the basis is consent, the controller must be able to
  demonstrate it, and the person may withdraw it at any time.
- Article 9: processing data concerning health, and biometric data for the
  purpose of uniquely identifying a person, is prohibited unless a
  condition of Article 9(2) applies; explicit consent is one. Article
  4(14) defines biometric data as data that results from specific
  technical processing of a person's physical, physiological or behavioral
  characteristics and that allows or confirms their unique
  identification. A voice recording is under Article 9 on that ground
  when it is processed to identify the speaker.
- Articles 13 and 14: when data is collected from the person, the
  controller gives, at that time, the information Article 13 lists, the
  purposes, the legal basis and the storage period among them. When the
  data comes from somewhere else, Article 14 has the controller give it
  within a reasonable period, one month at the latest.
- Article 15: the person has the right to know whether their data is
  processed, to access it and to receive a copy. Article 12(3) gives the
  controller one month to answer, which it may extend by two.
- Article 17: the controller erases personal data without undue delay
  when a listed ground applies, such as data no longer needed for its
  purpose, or consent withdrawn with no other legal ground. Article 17(3)
  excepts processing that is necessary to comply with a legal obligation,
  or to establish, exercise or defend legal claims, among others.
- Article 20: where processing rests on consent or a contract and is
  automated, the person may receive the data they provided in a
  structured, commonly used and machine-readable format, and pass it to
  another controller.
- Articles 28 and 32: a controller uses only processors that give
  sufficient guarantees, and both put in place security appropriate to
  the risk, "including inter alia as appropriate" encryption.
- Article 30: controllers and processors keep a record of their
  processing activities. Article 30(5) excepts an enterprise of fewer
  than 250 people, unless its processing is likely to result in a risk to
  people's rights, is not occasional, or includes the data of Article
  9(1).
- Articles 33 and 34: the controller notifies a personal data breach to
  the supervisory authority without undue delay and, where feasible,
  within 72 hours of becoming aware of it, unless the breach is unlikely
  to result in a risk to people's rights; it tells the people concerned
  when the risk to them is likely to be high.
- Article 35: before processing that is likely to result in a high risk,
  the controller assesses its impact on the protection of personal data.
  Processing the data of Article 9(1) on a large scale is one of the
  cases in which Article 35(3) requires that assessment.
- Articles 44 to 49: personal data goes to a country outside the Union
  only under the conditions of Chapter V. Those are a Commission decision
  that the country's protection is adequate (Article 45); appropriate
  safeguards, such as standard data protection clauses adopted by the
  Commission (Article 46) or binding corporate rules (Article 47); or a
  derogation for a specific situation, such as the person's explicit
  consent after being told of the risks (Article 49). Under Article 48, a
  judgment or administrative decision of a country outside the Union that
  requires a transfer is recognized only if it rests on an international
  agreement.
- Article 88: Member States may set more specific rules for employees'
  data. Those national rules are [not covered here](#not-covered-here).

Guidelines of the European Data Protection Board, which are guidance and
not law:

- [Guidelines 05/2020 on consent](https://www.edpb.europa.eu/system/files/documents/files/file1/edpb_guidelines_202005_consent_en.pdf):
  consent can be obtained through a recorded oral statement (paragraph
  79), and explicit consent through a telephone conversation, when the
  information is fair, intelligible and clear and the person gives a
  specific confirmation, such as pressing a button or saying so
  (paragraph 95).
- [Guidelines 01/2022 on the right of access](https://www.edpb.europa.eu/system/files/documents/2023-04/edpb_guidelines_202201_data_subject_rights_access_v2_en.pdf):
  recordings of telephone conversations between the person and the
  controller, and their transcriptions, may fall under the right of
  access where they are personal data; the first copy is free, even where
  the controller considers the cost of copying a recording high.
- [Guidelines 02/2021 on virtual voice assistants](https://www.edpb.europa.eu/system/files/documents/2021-07/edpb_guidelines_202102_on_vva_v2.0_adopted_en.pdf),
  paragraphs 30 and 31: "voice data is inherently biometric personal
  data"; when it is processed to uniquely identify a person, the
  processing needs a legal basis in Article 6 and a derogation from
  Article 9. A controller that learns it has collected personal data by
  accident verifies that it has a legal basis for each purpose, and
  otherwise deletes the data.

For software that analyzes recordings, the Artificial Intelligence Act,
[Regulation (EU) 2024/1689](https://eur-lex.europa.eu/eli/reg/2024/1689/oj):
an emotion recognition system is an AI system that identifies or infers
people's emotions or intentions from their biometric data (Article
3(39)). Using an AI system to infer a person's emotions in the workplace
or in education institutions is prohibited, except for medical or safety
reasons (Article 5(1)(f)). Whoever deploys an emotion recognition or
biometric categorization system informs the people exposed to it (Article
50(3)). The regulation applies from 2 August 2026, and its Chapters I and
II, Article 5 among them, from 2 February 2025 (Article 113).

### Austria

**Recording.** The
[Strafgesetzbuch](https://www.ris.bka.gv.at/NormDokument.wxe?Abfrage=Bundesnormen&Gesetzesnummer=10002296&Paragraf=120)
(in German):

- [§ 119(1)](https://www.ris.bka.gv.at/NormDokument.wxe?Abfrage=Bundesnormen&Gesetzesnummer=10002296&Paragraf=119):
  using a device attached to a telecommunications or computer system, in
  order to learn the content of a message not meant for the person, is
  punished with up to two years' imprisonment. It is prosecuted only with
  the injured person's authorization.
- § 120(1), (2) and (2a): using a sound recorder or listening device to
  learn of another person's non-public statement that is not meant for
  the user is punished with up to one year or a fine. So is passing a
  recording of a non-public statement to a third party without the
  speaker's agreement. Recording a telecommunications message that is
  not meant for the person recording, with that intent, is punished with
  up to three months or a fine.

**Keeping.** The GDPR, under [European Union](#european-union). Austrian
law that adds to it was not reviewed.

### Denmark

**Recording.**
[Straffeloven, § 263(2), no. 2](https://www.retsinformation.dk/eli/lta/2024/1145)
(in Danish; consolidated act no. 1145 of 5 November 2024): whoever,
without right, uses a device to secretly listen to or record statements
made in private, telephone conversations or other conversations between
others, or a closed meeting in which the person takes no part, is
punished with a fine or up to six months' imprisonment.

**Keeping.** The GDPR, under [European Union](#european-union). Danish
law that adds to it was not reviewed.

### Finland

**Recording.** The
[Criminal Code (39/1889)](https://www.finlex.fi/en/legislation/translations/1889/eng/39-001),
chapter 24, section 5, in the Ministry of Justice's English translation:
eavesdropping is unlawfully listening to or recording, with a technical
device, talk in a place of domestic privacy that is not intended for the
person's knowledge, or doing so secretly elsewhere where the speaker has
no reason to believe a third party is listening. It is punished with a
fine or up to one year's imprisonment.

**Keeping.** The GDPR, under [European Union](#european-union). Finnish
law that adds to it was not reviewed.

### Germany

**Recording.**

- [Strafgesetzbuch § 201](https://www.gesetze-im-internet.de/stgb/__201.html)
  (in German; the Ministry's
  [English translation of the code](https://www.gesetze-im-internet.de/englisch_stgb/englisch_stgb.html)):
  whoever, without being allowed to, makes an audio recording of the
  privately spoken words of another, or uses or passes on such a
  recording, or listens in with a device, is punished with up to three
  years' imprisonment or a fine (subsections (1) and (2)).
- [TDDDG § 3](https://www.gesetze-im-internet.de/ttdsg/__3.html) (in
  German; formerly the TTDSG): the content and circumstances of
  telecommunications are under telecommunications secrecy. Providers and
  operators may not obtain knowledge of them beyond what providing the
  service or protecting their systems requires.

**Keeping.** The GDPR, under [European Union](#european-union). The
conference of Germany's data-protection authorities resolved, in its
[resolution of 23 March 2018 on recording telephone calls](https://www.bfdi.bund.de/SharedDocs/Downloads/DE/DSK/DSKBeschluessePositionspapiere/DSK_20180323_Beschluss_Telefongespraeche.pdf?__blob=publicationFile&v=3)
(in German), that recording a call is as a rule permitted only with the
consent of the outside party as well. That party is asked before the
recording starts, and agrees by an unambiguous act such as saying "yes"
or pressing a key. Being offered a chance to object and then continuing
the call is not consent. The consent does not cover biometric analysis.
The controller must be able to show that informed consent was given. The
resolution leaves employees' data aside. German law that adds to the
GDPR was not reviewed.

### France

**Recording.**

- [Code pénal, article 226-1](https://www.legifrance.gouv.fr/codes/article_lc/LEGIARTI000049312755)
  (in French): capturing, recording or transmitting words spoken in
  private or in confidence without their author's consent, so as to
  intrude on private life, is punished by one year's imprisonment and a
  fine of 45,000 euros. Consent is presumed when it is done in plain
  sight of those concerned and they do not object.
- The data-protection authority's page on
  [listening to and recording calls at the workplace](https://www.cnil.fr/fr/lecoute-et-lenregistrement-des-appels-sur-le-lieu-de-travail)
  (in French): an employer may not listen or record permanently or
  systematically unless a legal text provides for it; employees and
  callers must be informed, and callers of their right to object;
  recordings are kept six months at most unless a text sets a period.

**Keeping.** The GDPR, under [European Union](#european-union). French
law that adds to it was not reviewed.

### Hungary

**Recording.**
[Act C of 2012 on the Criminal Code, section 224(1)(b)](https://njt.hu/jogszabaly/2012-100-00-00)
(in Hungarian): secretly obtaining a message sent to another person over
an electronic communications network, an information system included, is
a misdemeanor punished with confinement, unless a more serious offense
applies.

**Keeping.** The GDPR, under [European Union](#european-union). Hungarian
law that adds to it was not reviewed.

### Ireland

**Recording.** The
[Postal and Telecommunications Services Act 1983, section 98](https://revisedacts.lawreform.ie/eli/1983/act/24/section/98/revised/en/html),
in the Law Reform Commission's revised text: intercepting
telecommunications messages is an offense (subsection (1)). "Intercept"
means to listen to or record a message in the course of transmission, but
not where either the sender or the intended recipient has consented
(subsection (6)).

**Keeping.** The GDPR, under [European Union](#european-union). Irish law
that adds to it was not reviewed.

### Netherlands

**Recording.**
[Wetboek van Strafrecht, article 139c](https://wetten.overheid.nl/jci1.3:c:BWBR0001854&boek=Tweede&titeldeel=V&artikel=139c)
(in Dutch): whoever intentionally and unlawfully taps or records, with a
technical device, data not intended for them that is transferred by
telecommunication is punished by up to two years' imprisonment or a fine.
The exceptions include tapping by, or on the instruction of, the person
entitled to the connection, save in a case of evident abuse.

**Keeping.** The GDPR, under [European Union](#european-union). Dutch law
that adds to it was not reviewed.

### Poland

**Recording.**
[Kodeks karny, article 267](https://isap.sejm.gov.pl/isap.nsf/download.xsp/WDU19970880553/U/D19970553Lj.pdf)
(in Polish): gaining access without authorization to information not
intended for the person, by connecting to a telecommunications network,
is punished with a fine, restriction of liberty or up to two years'
imprisonment (§ 1). The same applies to whoever installs or uses a
listening device, or another device or software, to obtain information
the person has no right to (§ 3).

**Keeping.** The GDPR, under [European Union](#european-union). Polish
law that adds to it was not reviewed.

### Portugal

**Recording.** The
[Código Penal](https://diariodarepublica.pt/dr/legislacao-consolidada/decreto-lei/1995-34437675)
(in Portuguese):

- Article 194(2): whoever, without consent, intrudes into the content of
  a telecommunication or learns of it is punished with up to one year's
  imprisonment or a fine of up to 240 days.
- Article 199(1): the same penalty applies to whoever, without consent,
  records words spoken by another person and not intended for the public,
  even if they are addressed to the person recording, or uses such a
  recording, even one lawfully made.

**Keeping.** The GDPR, under [European Union](#european-union).
Portuguese law that adds to it was not reviewed.

### Spain

**Recording.**

- [Constitución Española, article 18.3](https://www.boe.es/buscar/act.php?id=BOE-A-1978-31229#a18)
  (in Spanish): the secrecy of communications, in particular postal,
  telegraphic and telephone communications, is guaranteed except by
  judicial decision.
- [Código Penal, article 197.1](https://www.boe.es/buscar/act.php?id=BOE-A-1995-25444#a197)
  (in Spanish): whoever, to discover another's secrets or breach their
  privacy, without their consent intercepts their telecommunications or
  uses devices to listen to, transmit or record sound is punished by one
  to four years' imprisonment and a fine.

**Keeping.** The GDPR, under [European Union](#european-union). Spanish
law that adds to it was not reviewed.

### Sweden

**Recording.**
[Brottsbalken, chapter 4](https://www.riksdagen.se/sv/dokument-och-lagar/dokument/svensk-forfattningssamling/brottsbalk-1962700_sfs-1962-700/)
(in Swedish):

- Section 8: unlawfully obtaining access to a message that a postal or
  telecommunications company conveys by post or in an electronic
  communications network is punished with a fine or up to two years'
  imprisonment.
- Section 9 a: so is whoever unlawfully and secretly, with a technical
  aid, listens to or records speech in private, or a conversation
  between others in which the person takes no part.

**Keeping.** The GDPR, under [European Union](#european-union). Swedish
law that adds to it was not reviewed.

### United Kingdom

**Recording.**

- Investigatory Powers Act 2016,
  [section 3](https://www.legislation.gov.uk/ukpga/2016/25/section/3):
  intentionally intercepting a communication in the course of its
  transmission by a public or private telecommunication system in the
  United Kingdom, without lawful authority, is an offense. That is not so
  for a private system when it is done by, or with the consent of, a
  person with a right to control it.
- [Section 44](https://www.legislation.gov.uk/ukpga/2016/25/section/44):
  interception is permitted if the sender and the intended recipient have
  each consented.
- [Section 46](https://www.legislation.gov.uk/ukpga/2016/25/section/46)
  and the Investigatory Powers (Interception by Businesses etc. for
  Monitoring and Record-keeping Purposes) Regulations 2018,
  [regulation 3](https://www.legislation.gov.uk/uksi/2018/356/regulation/3)
  and
  [regulation 4](https://www.legislation.gov.uk/uksi/2018/356/regulation/4):
  interception by, or with the consent of, the system controller is
  permitted for the purposes the regulations list, such as establishing
  facts, regulatory compliance, standards, crime, use that is not
  permitted and effective operation, only if the controller has made all
  reasonable efforts to inform every person who may use the system that
  communications may be intercepted.
- The Information Commissioner's guidance on monitoring workers,
  [Can we monitor telephone calls?](https://ico.org.uk/for-organisations/uk-gdpr-guidance-and-resources/employment/monitoring-workers/specific-data-protection-considerations-for-different-ways-or-methods-of-monitoring-workers/):
  "It is not usually proportionate to monitor or record the content of
  calls in all cases"; business calls could be monitored where necessary
  for evidence of transactions, training or quality control.

**Keeping.** The UK GDPR,
[Regulation (EU) 2016/679 as it forms part of UK law](https://www.legislation.gov.uk/eur/2016/679/contents):
Articles 5 (storage limitation), 6 (lawful basis), 9 (special categories),
15 (access) and 17 (erasure) read as the European Union's articles above
do. The
[Data Protection Act 2018](https://www.legislation.gov.uk/ukpga/2018/12/contents)
stands beside it; this page does not summarize that Act.

### Norway

**Recording.**
[Straffeloven, § 205(a)](https://lovdata.no/lov/2005-05-20-28/%C2%A7205)
(in Norwegian): whoever, without right, uses a technical aid to secretly
listen to or secretly record a telephone conversation or other
communication between others, or a closed meeting, is punished with a
fine or up to two years' imprisonment.

**Keeping.** Not reviewed.

### Switzerland

**Recording.** The
[Swiss Criminal Code](https://www.fedlex.admin.ch/eli/cc/54/757_781_799/en),
in the federal English translation, which has no legal force:

- Article 179bis: listening in on or recording, with a listening device,
  a private conversation between other people without the permission of
  all participants is punished, on complaint, with up to three years'
  imprisonment or a monetary penalty.
- Article 179ter: a participant who records a private conversation
  without the permission of the other participants is punished, on
  complaint, with up to one year or a monetary penalty.

**Keeping.** Not reviewed. The Federal Act on Data Protection was not
read.

### Brazil

**Recording.**
[Lei nº 9.296 of 1996](https://www.planalto.gov.br/ccivil_03/leis/l9296.htm)
(in Portuguese): interception of telephone communications for criminal
evidence depends on a judge's order (Article 1). Intercepting telephone,
computer or telematic communications without a judge's authorization, or
for purposes the law does not allow, is a crime, punished by two to four
years' imprisonment and a fine (Article 10).

**Keeping.** The Lei Geral de Proteção de Dados Pessoais,
[Lei nº 13.709 of 2018](https://www.planalto.gov.br/ccivil_03/_ato2015-2018/2018/lei/l13709.htm)
(in Portuguese):

- Article 7: personal data is processed only in the cases the article
  lists; the consent of the data subject and a legal or regulatory
  obligation of the controller are two of them.
- Articles 5(II) and 11: data on health and biometric data are sensitive
  personal data, processed only with specific consent or in the cases
  Article 11 lists.
- Articles 15 and 16: processing ends when its purpose is reached or the
  data is no longer necessary, and the data is then eliminated, except
  for the purposes Article 16 lists, a legal or regulatory obligation
  among them.
- Article 18: the data subject may obtain confirmation of processing,
  access, and elimination of data processed with consent.
- Article 33: international transfer is permitted only in the cases the
  article lists.

### Australia

**Recording.**

- Commonwealth,
  [Telecommunications (Interception and Access) Act 1979](https://www.legislation.gov.au/C2004A02124/latest/text):
  a person shall not intercept a communication passing over a
  telecommunications system (section 7(1)). Interception is listening to
  or recording it in its passage without the knowledge of the person
  making the communication (section 6(1)).
- New South Wales,
  [Surveillance Devices Act 2007, section 7](https://legislation.nsw.gov.au/view/html/inforce/current/act-2007-064#sec.7):
  using a listening device to record a private conversation is an offense
  (subsection (1)). A party may record if all principal parties consent,
  or if one consents and the recording is reasonably necessary to protect
  that party's lawful interests or is not made to be communicated to
  people who are not parties (subsection (3)).
- Victoria,
  [Surveillance Devices Act 1999](https://www.legislation.vic.gov.au/in-force/acts/surveillance-devices-act-1999),
  section 6(1): a person must not use a listening device to record a
  private conversation to which the person is not a party without the
  consent of each party.
- Queensland,
  [Invasion of Privacy Act 1971, section 43](https://www.legislation.qld.gov.au/view/html/inforce/current/act-1971-050#sec.43):
  using a listening device to record a private conversation is an offense
  (subsection (1)); not where the person using it is a party (subsection
  (2)(a)).
- South Australia,
  [Surveillance Devices Act 2016](https://www.legislation.sa.gov.au/lz?path=%2FC%2FA%2FSURVEILLANCE%20DEVICES%20ACT%202016),
  section 4: a person must not use a listening device to record a private
  conversation, whether or not a party (subsection (1)). A party may
  record if all principal parties consent, or if it is reasonably
  necessary to protect that person's lawful interests (subsection
  (2)(a)).
- Western Australia,
  [Surveillance Devices Act 1998](https://www.legislation.wa.gov.au/legislation/statutes.nsf/main_mrtitle_946_homepage.html),
  section 5: a person shall not use a listening device to record a
  private conversation, whether or not a party (subsection (1)). It is
  allowed where each principal party consents, or where one consents and
  it is reasonably necessary to protect that party's lawful interests
  (subsection (3)).
- Tasmania,
  [Listening Devices Act 1991](https://www.legislation.tas.gov.au/view/html/inforce/current/act-1991-021),
  section 5(3): a party may record a private conversation if all
  principal parties consent, or if one consents and the recording is
  reasonably necessary to protect that party's lawful interests or is
  not made to be communicated to people who are not parties.
- Northern Territory,
  [Surveillance Devices Act 2007](https://legislation.nt.gov.au/en/Legislation/SURVEILLANCE-DEVICES-ACT-2007),
  section 11(1): it is an offense to use a listening device to record a
  private conversation to which the person is not a party, knowing that
  each party has not consented.
- Australian Capital Territory,
  [Listening Devices Act 1992](https://www.legislation.act.gov.au/a/1992-57/),
  section 4: a person must not use a listening device intending to record
  a private conversation, whether or not a party (subsection (1)). A
  party may record if each principal party consents, or if one principal
  party consents and considers it necessary to protect that party's
  lawful interests, or the recording is not made to be communicated to
  people who are not parties (subsection (3)).

**Keeping.** The Australian Privacy Principles, Schedule 1 of the
[Privacy Act 1988](https://www.legislation.gov.au/C2004A03712/latest/text),
as the
[Office of the Australian Information Commissioner publishes them](https://www.oaic.gov.au/privacy/australian-privacy-principles/read-the-australian-privacy-principles):

- Principle 3.3: sensitive information is collected only with the
  individual's consent, with exceptions.
- Principle 5.1: at or before collection, or as soon as practicable
  after, the entity takes reasonable steps to notify the individual.
- Principle 8.1: before it discloses personal information to a recipient
  overseas, the entity takes reasonable steps to ensure the recipient
  does not breach the principles.
- Principle 11.2: an entity that no longer needs personal information for
  a permitted purpose, and is not required by law to keep it, takes
  reasonable steps to destroy or de-identify it.
- Principle 12.1: on request, the entity gives the individual access to
  their personal information.

### New Zealand

**Recording.**
[Crimes Act 1961, section 216B](https://www.legislation.govt.nz/act/public/1961/0043/latest/DLM329814.html):
intentionally intercepting a private communication with an interception
device carries up to two years' imprisonment (subsection (1)). It does not
apply where the person intercepting is a party to the communication
(subsection (2)(a)).

**Keeping.** Not reviewed.

### China

**Recording.** Not reviewed.

**Keeping.** The
[Personal Information Protection Law](https://www.cac.gov.cn/2021-08/20/c_1631050028355286.htm)
(in Chinese):

- Article 3: it applies to handling personal information inside China,
  and to handling abroad the information of people in China in order to
  offer them products or services or to analyze their behavior.
- Articles 13 and 14: personal information is handled only in a listed
  case. The person's consent is the first; a contract with the person and
  a statutory duty are others. Consent is voluntary, explicit and fully
  informed.
- Article 19: it is kept for the shortest time the purpose needs, unless
  a law or administrative regulation says otherwise.
- Articles 28 and 29: sensitive personal information, which includes
  biometric information, health information and financial accounts,
  needs the person's separate consent.
- Articles 38 and 39: providing personal information outside China needs
  one of the listed conditions, which are a security assessment by the
  state cyberspace authority, certification, or a contract on the
  authority's standard terms, among others. The person is told who
  receives it and for what purpose, and gives separate consent.
- Article 40: operators of critical information infrastructure, and
  handlers of personal information above the amount the state cyberspace
  authority sets, store in China the personal information they collect
  and produce there. To provide it abroad they pass the authority's
  security assessment.
- Articles 45 and 47: the person may consult and copy their personal
  information. The handler deletes it when the purpose is achieved or it
  is no longer needed, when the retention period ends, or when consent is
  withdrawn. Where a retention period set by law has not ended, the
  handler stops all handling other than storage and the necessary
  security measures.

### Hong Kong

**Recording.** Not reviewed.

**Keeping.** The
[Personal Data (Privacy) Ordinance (Cap. 486)](https://www.elegislation.gov.hk/hk/cap486!en),
whose Schedule 1 sets the data protection principles:

- Principle 1: personal data is collected only for a lawful purpose
  directly related to a function or activity of the data user, where the
  collection is necessary for that purpose and the data is adequate but
  not excessive.
- Principle 2(2) and section 26: personal data is not kept longer than
  the purpose needs. A data user takes all practicable steps to erase
  data no longer required for the purpose it was used for, unless a law
  prohibits the erasure or it is in the public interest to keep the
  data.
- Principle 3: personal data is not used for a new purpose without the
  person's prescribed consent.
- Principle 6: a person may ascertain whether a data user holds their
  personal data, and request access to it within a reasonable time.
- Section 33, on transfer of personal data out of Hong Kong, is printed
  with the note "not yet in operation".

### India

**Recording.** The
[Telecommunications Act, 2023](https://egazette.gov.in/WriteReadData/2023/250880.pdf):
interception of messages may be directed by government order on the
grounds the Act lists (section 20(2)). Whoever intercepts a message
unlawfully is punished with up to three years' imprisonment, a fine of up
to two crore rupees, or both (section 42(2)(b)). The Act's sections come into
force on the dates notified (section 1(3)); which of them are in force was
not checked.

**Keeping.** The
[Digital Personal Data Protection Act, 2023](https://www.meity.gov.in/static/uploads/2024/06/2bf1f0e9f04e6fb4f8fef35e82c42aa5.pdf):

- Section 4: personal data is processed only for a lawful purpose, with
  the consent of the Data Principal or for a legitimate use the Act
  lists. Sections 5 and 6: a request for consent comes with a notice, and
  consent is free, specific, informed, unconditional and unambiguous.
- Section 8(7): the Data Fiduciary erases personal data when consent is
  withdrawn or as soon as the specified purpose is no longer served,
  whichever is earlier, unless a law requires it to be kept.
- Sections 11 and 12: rights to obtain information about the data
  processed, and to correction and erasure.
- Section 16: the Central Government may restrict transfers to countries
  it notifies.

These sections are not all in force. The
[notification of 13 November 2025, G.S.R. 843(E)](https://www.meity.gov.in/static/uploads/2025/11/c56ceae6c383460ca69577428d36828b.pdf),
brings sections 3 to 5, most of section 6 and sections 7 to 17 into force
eighteen months after its publication.

### Indonesia

**Recording.** Not reviewed.

**Keeping.**
[Law No. 27 of 2022 on Personal Data Protection](https://peraturan.bpk.go.id/Download/224884/UU%20Nomor%2027%20Tahun%202022.pdf)
(in Indonesian):

- Article 4(2): personal data of a specific nature includes health data
  and biometric data.
- Article 20: a controller must have a basis for processing personal
  data. Consent is the first one listed.
- Articles 7 and 8: the person has the right to access their personal
  data and obtain a copy, and to end the processing of it and have it
  deleted or destroyed.
- Articles 43 and 44: the controller must delete personal data when it
  is no longer needed for the purpose of processing or when the person
  has withdrawn consent, and must destroy it when its retention period
  has ended.
- Article 56: a controller that transfers personal data out of Indonesia
  must make sure the receiving country's protection is equal to or
  higher than this law's. Failing that, it must make sure there is
  adequate and binding protection. Failing that too, it must obtain the
  person's consent.

### Japan

**Recording.** The
[Telecommunications Business Act (Act No. 86 of 1984)](https://laws.e-gov.go.jp/law/359AC0000000086),
Article 4 (in Japanese): the secrecy of communications being handled by a
telecommunications carrier must not be violated. No rule on a party
recording its own call was read.

**Keeping.** The Act on the Protection of Personal Information (Act No. 57
of 2003). The
[Personal Information Protection Commission's page of laws](https://www.ppc.go.jp/en/legal/)
links the English translation of the consolidated text; only the Japanese
text has legal effect:

- Articles 17 and 18: a business specifies the purpose of use as far as
  possible, and does not handle personal information beyond it without
  the person's prior consent.
- Article 20(2): sensitive personal information is not acquired without
  prior consent, with exceptions. Article 21: the purpose of use is told
  to the person or made public.
- Article 22: a business endeavors to delete personal data without delay
  when it no longer needs it.
- Articles 27 and 28: personal data is not provided to a third party, or
  to one in a foreign country, without prior consent, with exceptions.
- Articles 33 and 35: the person may request disclosure of the personal
  data held, and may request that its use cease or that it be deleted
  when it was handled or obtained in violation of Articles 18 to 20.

### Malaysia

**Recording.** The
[Communications and Multimedia Act 1998 (Act 588)](https://www.mcmc.gov.my/skmmgovmy/media/General/pdf/Act588bi_3.pdf),
section 234(1): it is an offense to intercept any communications, to
attempt to or to procure another to, or to disclose or use their contents
knowing where they came from, without lawful authority under the Act or
another written law.

**Keeping.** The
[Personal Data Protection Act 2010 (Act 709)](https://www.pdp.gov.my/wp-content/uploads/2024/07/UNDANG-UNDANG-MALAYSIA_AKTA_PERLINDUNGAN_DATA_PERIBADI_2010_709_MALAY_AND-ENG_V2022.pdf),
in the text the Commissioner publishes, which is dated 2022. Amendments
made after it were not reviewed:

- Section 6: personal data is not processed unless the person has
  consented. Sensitive personal data, which includes information on
  physical or mental health, is processed only as section 40 allows.
- Section 10: personal data is not kept longer than the purpose needs,
  and the data user takes all reasonable steps to destroy or permanently
  delete it once the purpose no longer requires it.
- Section 12: the person is given access to their personal data and may
  correct it.
- Section 129 of that text allows transfer out of Malaysia only to places
  the Minister specifies.

### Philippines

**Recording.** Not reviewed.

**Keeping.** The
[Data Privacy Act of 2012, Republic Act No. 10173](https://privacy.gov.ph/data-privacy-act/):

- Sections 3(b) and 12: processing is permitted only if no law prohibits
  it and a listed condition exists. The person's consent is the first.
  Consent is evidenced by written, electronic or recorded means.
- Section 13: processing sensitive personal information, which includes
  information about a person's health, and privileged information is
  prohibited except in listed cases. One is consent, specific to the
  purpose and given before the processing; for privileged information,
  the consent of all parties to the exchange.
- Section 11(e) and (f): personal information is retained only as long
  as necessary for the purposes it was obtained for, for legal claims,
  for legitimate business purposes, or as a law provides.
- Section 16: the person has reasonable access, on demand, to their
  personal information, and may have it blocked, removed or destroyed
  when it is, among other grounds, unlawfully obtained or no longer
  necessary for the purposes it was collected for.
- Section 21: a controller stays responsible for personal information it
  transfers to a third party for processing, in the country or abroad,
  and uses contractual or other reasonable means to give it a comparable
  level of protection.

### Saudi Arabia

**Recording.** Not reviewed.

**Keeping.** The
[Personal Data Protection Law](https://sdaia.gov.sa/en/SDAIA/about/Documents/Personal%20Data%20English%20V2-23April2023-%20Reviewed-.pdf),
in the English text the Saudi Data and AI Authority publishes:

- Article 2: it applies to processing personal data in the Kingdom, and
  to processing by a party outside it of the data of people who reside
  in the Kingdom.
- Article 5: personal data is not processed, and the purpose of
  processing is not changed, without the person's consent, except in the
  cases the Law states. Consent may be withdrawn at any time.
- Article 1: sensitive data includes health data, and biometric data
  used to identify the person.
- Article 4: the person has the right to be told the legal basis and
  purpose of collection, to access their data, and to request its
  destruction when it is no longer needed.
- Article 18: the controller destroys personal data without undue delay
  when it is no longer necessary for the purpose it was collected for,
  and keeps it in the cases the article lists.
- Article 29: personal data is transferred out of the Kingdom only for a
  listed purpose and on conditions. The transfer must not prejudice
  national security, the protection abroad must be at least equivalent
  to the Law's, and the data is limited to the minimum needed.

### Singapore

**Recording.** Not reviewed.

**Keeping.** The
[Personal Data Protection Act 2012](https://sso.agc.gov.sg/Act/PDPA2012):

- Section 13: no collection, use or disclosure of personal data unless
  the individual consents or is deemed to consent, or the Act or another
  law allows it without consent. Section 16: consent may be withdrawn on
  reasonable notice.
- Section 20: the individual is told the purposes on or before
  collection.
- Section 21: on request, the individual is given their personal data and
  information on how it has been used or disclosed.
- Section 25: documents containing personal data are no longer kept, or
  are made anonymous, as soon as the purpose of collection is no longer
  served and keeping them is no longer necessary for legal or business
  purposes.
- Section 26: no transfer outside Singapore except as the Act prescribes.

### South Korea

**Recording.** Not reviewed.

**Keeping.** The
[Personal Information Protection Act](https://elaw.klri.re.kr/eng_service/lawView.do?hseq=62389&lang=ENG),
in the Korea Legislation Research Institute's English translation of the
text as amended by Act No. 19234 of 14 March 2023:

- Article 15(1): a controller may collect personal information in the
  listed cases, and use it within the purpose of collection. The
  person's consent is the first; a duty under a statute is another.
- Article 21(1): personal information is destroyed without delay when it
  becomes unnecessary, as when the retention period ends or the purpose
  is attained, unless another statute requires it to be kept.
- Article 28-8(1): personal information is not provided, entrusted for
  processing or stored across the border except in a listed case. The
  person's separate consent is the first.
- Articles 35 and 36: the person may request access to their personal
  information, and its correction or erasure. It is not erased where
  another statute requires that it be collected.
- Article 37: the person may ask the controller to suspend processing,
  or withdraw consent to it.

### Sri Lanka

**Recording.** Not reviewed.

**Keeping.** The
[Personal Data Protection Act, No. 9 of 2022](https://www.parliament.lk/uploads/acts/gbills/english/6242.pdf),
as certified on 19 March 2022. Its provisions come into operation on
dates the Minister appoints; which are in operation, and later
amendments, were not checked:

- Section 5 and Schedule I: processing is lawful when the controller
  meets a condition of Schedule I, of which the person's consent is the
  first. Special categories of personal data need a condition of
  Schedule II.
- Section 9: personal data is kept in a form that identifies people only
  for as long as the purposes of processing need.
- Sections 13 and 16: on a written request, the person is told whether
  their data has been processed and given access to it, and may have it
  erased in listed circumstances, such as consent withdrawn.
- Section 26: a public authority processes personal data only in Sri
  Lanka, unless the category of data is one permitted to be processed in
  a country that has an adequacy decision. Other controllers and
  processors may process it in a country with an adequacy decision, or
  elsewhere only where they keep to the Act's obligations.

### Taiwan

**Recording.** The
[Communication Security and Surveillance Act](https://law.moj.gov.tw/ENG/LawClass/LawAll.aspx?pcode=K0060044),
in the Ministry of Justice's English translation: illegally monitoring
other people's communications is punished with up to five years'
imprisonment (Article 24). It is not punishable where the person is a
party to the communication, or has the consent of one party, and the
conduct is not for an illegal purpose (Article 29).

**Keeping.** The
[Personal Data Protection Act](https://law.moj.gov.tw/ENG/LawClass/LawAll.aspx?pcode=I0050021),
in the Ministry's English translation:

- Article 5: personal data is collected, processed and used in good
  faith and within what the specific purpose needs.
- Article 6: medical records and data on healthcare, genetics, sex life,
  physical examination and criminal records are not collected, processed
  or used except on a listed basis.
- Article 8: the person is told, at collection, the information the
  article lists.
- Article 19: a non-government agency collects or processes personal
  data for a specific purpose and on a listed basis. A requirement of
  law, a contract with the person, and the person's consent are among
  them.
- Articles 10 and 11: on request, the agency lets the person review
  their personal data or gives a copy. When the purpose no longer exists
  or the period ends, it erases the data or stops processing and using
  it, on its own or on request, unless that is necessary for an official
  or business duty or the person has agreed in writing.
- Article 21: the authority may restrict a non-government agency's
  transfer of personal data across the border in four cases, one being
  that the receiving country lacks proper rules on protecting personal
  data.

### Thailand

**Recording.** Not reviewed.

**Keeping.** The
[Personal Data Protection Act, B.E. 2562 (2019)](https://www.mdes.go.th/law/detail/3577-Personal-Data-Protection-Act-B-E--2562--2019-),
in the unofficial English translation on the site of the Ministry of
Digital Economy and Society:

- Section 5: it applies to a controller or processor in Thailand
  wherever the collection, use or disclosure takes place, and to one
  outside Thailand that offers goods or services to people in Thailand.
- Sections 19 and 24: personal data is not collected, used or disclosed
  without the person's consent, given before or at that time, unless
  this Act or another law permits it. Section 24 lists the cases in
  which data may be collected without consent.
- Section 23: the person is told, before or at collection, the purpose
  and the other details the section lists.
- Section 26: collecting data on health, biometric data and the other
  kinds the section names is prohibited without explicit consent, with
  exceptions.
- Section 28: personal data is sent to a foreign country only where that
  country has an adequate standard of data protection, with exceptions.
- Sections 33 and 37(3): the person may have their data erased,
  destroyed or made anonymous on listed grounds, such as data no longer
  necessary for its purpose. The controller has a system to erase or
  destroy personal data when the retention period ends.

### Turkey

**Recording.** The
[Turkish Penal Code, Law No. 5237](https://www.mevzuat.gov.tr/mevzuatmetin/1.5.5237.pdf)
(in Turkish):

- Article 132(1): violating the confidentiality of communication between
  people is punished with one to three years' imprisonment, and more
  where it is done by recording the content.
- Article 133(1) and (2): listening with a device to, or recording, a
  non-public conversation between other people without the consent of
  any of them is punished with two to five years. Recording a non-public
  conversation one takes part in, without the consent of the other
  speakers, is punished with six months to two years or a judicial fine.

**Keeping.**
[Law No. 6698 on the Protection of Personal Data](https://www.kvkk.gov.tr/Icerik/6649/Personal-Data-Protection-Law),
in the English text the Personal Data Protection Authority publishes:

- Article 4(2): personal data is processed for specified, explicit and
  legitimate purposes, and stored for the period the relevant
  legislation sets or the purpose requires.
- Article 5: personal data is not processed without the person's
  explicit consent, unless a listed condition is met. A provision of
  law, a contract with the person, and a legal obligation of the
  controller are among them.
- Article 6: data on health and biometric data are among the special
  categories. Processing them is prohibited unless a listed condition
  is met, of which explicit consent is the first.
- Article 7: when the reasons for processing no longer exist, the
  controller erases, destroys or anonymizes the personal data, on its
  own or on the person's request.
- Article 9, as amended on 2 March 2024: personal data is transferred
  abroad when a condition of Article 5 or 6 is met and there is an
  adequacy decision for the destination, or, without one, when one of
  the listed appropriate safeguards is in place.
- Article 11: the person may learn whether their data is processed,
  request information about it, and request its rectification, and its
  erasure or destruction under Article 7.

### Vietnam

**Recording.** Not reviewed.

**Keeping.**
[Law No. 91/2025/QH15 on Personal Data Protection](https://congbaocdn.chinhphu.vn/CongBaoCP/VanBan/2025/6/45578/57730-1-2025971-97291-2025-qh15.pdf)
(in Vietnamese, as printed in the official gazette), in force from 1
January 2026:

- Article 4: the person has the right to know about the processing, to
  consent or not and to withdraw consent, to view and correct their
  data, and to request that it be provided, deleted or restricted.
- Article 9: consent is valid only when it is voluntary and the person
  knows the kind of data, the purpose and who controls the data.
- Article 14: personal data is deleted or destroyed when the person asks,
  when the purpose of processing is complete, and when the storage
  period set by law ends, among other cases.
- Article 20: moving personal data stored in Vietnam to a storage system
  outside it is a cross-border transfer. Whoever makes one prepares an
  impact assessment of the transfer and sends it to the data-protection
  authority within 60 days of the first transfer. The authority may
  order transfers stopped where the data may be used to harm national
  defense or security.

### South Africa

**Recording.** The
[Regulation of Interception of Communications and Provision of Communication-related Information Act 70 of 2002](https://www.justice.gov.za/legislation/acts/2002-070.pdf):
no person may intentionally intercept a communication (section 2). A
party to the communication may (section 4(1)), and anyone may with the
prior written consent of a party (section 5(1)). A business may intercept
indirect communications on its system for the purposes the Act lists,
with the system controller's consent, if it has made all reasonable
efforts to inform the system's users in advance or has their consent
(section 6).

**Keeping.** The
[Protection of Personal Information Act 4 of 2013](https://www.justice.gov.za/legislation/acts/2013-004.pdf):

- Section 11: personal information is processed only on a ground the
  section lists; the data subject's consent is one.
- Section 14: records are not kept longer than necessary for the purpose
  they were collected for, unless a law requires or allows it or another
  listed exception applies, and are then destroyed, deleted or
  de-identified as soon as reasonably practicable.
- Section 23: a data subject who proves their identity may ask whether a
  responsible party holds personal information about them, and for the
  record or a description of it.
- Sections 1 and 26: health information and biometric information, which
  the Act defines to include voice recognition, may not be processed
  unless an authorization of the Act applies.
- Section 72: personal information is not transferred to a third party
  in a foreign country unless a listed condition is met.

## Sector rules

A sector rule applies on top of the laws above. Some of these limit what
may be kept. Others **require** a firm to record conversations and to keep
the recordings for years.

### Health information: HIPAA (United States)

The HIPAA rules, 45 CFR Part 164, bind covered entities and their business
associates. A store of recorded conversations that hold protected health
information for such an entity is within them:

- [Section 164.502](https://www.ecfr.gov/current/title-45/section-164.502):
  protected health information is not used or disclosed except as the
  rule permits or requires, and is limited to the minimum necessary.
- [Section 164.312](https://www.ecfr.gov/current/title-45/section-164.312):
  technical safeguards for electronic protected health information.
  Access control and audit controls are standards; encryption is an
  "addressable" implementation specification.
- [Section 164.524](https://www.ecfr.gov/current/title-45/section-164.524):
  an individual has a right of access to their protected health
  information in a designated record set, and the covered entity acts on
  a request within 30 days.
- [Section 164.316(b)(2)](https://www.ecfr.gov/current/title-45/section-164.316):
  the documentation the security rule requires is kept for 6 years. That
  is the documentation of policies and procedures, not the health
  records.

### Payment-card data: PCI DSS

PCI DSS is an industry standard that card brands and acquirers apply by
contract; it is not a law. The PCI Security Standards Council's
[Information Supplement: Protecting Telephone-Based Payment Card Data](https://www.pcisecuritystandards.org/documents/Protecting_Telephone_Based_Payment_Card_Data_v3-0_nov_2018.pdf)
(version 3.0, November 2018) says of call recordings:

- sensitive authentication data, such as the card verification code,
  "must not be stored after authorization, even if encrypted";
- where a recording holds card verification codes, all sensitive
  authentication data must be securely deleted from it, or made
  unrecoverable, upon completion of the authorization process;
- "PCI DSS does not supersede local or regional laws, government
  regulations, or other legal requirements."

### Investment firms: MiFID II (European Union)

- [Directive 2014/65/EU](https://eur-lex.europa.eu/eli/dir/2014/65/oj),
  Article 16(7): an investment firm records the telephone conversations
  and electronic communications that relate to dealing on own account and
  to receiving, transmitting and executing client orders. It notifies
  clients that the calls will be recorded. The records are kept for five
  years, and up to seven where the competent authority asks.
- [Commission Delegated Regulation (EU) 2017/565](https://eur-lex.europa.eu/eli/reg_del/2017/565/oj),
  Article 76: the firm has a written policy on recording telephone
  conversations and electronic communications.

### Investment firms: FCA Handbook (United Kingdom)

[SYSC 10A](https://handbook.fca.org.uk/handbook/sysc10a/sysc10as1): a
firm takes all reasonable steps to record the telephone conversations that
relate to the activities in financial instruments the chapter lists
(10A.1.6R). The records are given to the client on request, and kept for
five years, and up to seven where the FCA asks (10A.1.14R).

### Broker-dealers and swap dealers: SEC, CFTC and FINRA (United States)

- [17 CFR 240.17a-4(b)(4)](https://www.ecfr.gov/current/title-17/section-240.17a-4):
  a broker or dealer preserves the communications that relate to its
  business for not less than three years, the first two in an easily
  accessible place. "Communications" includes the recordings of telephone
  calls that section 15F(g)(1) of the Exchange Act requires.
- [17 CFR 23.202(a)(1)](https://www.ecfr.gov/current/title-17/section-23.202):
  a swap dealer or major swap participant makes and keeps records of all
  oral and written communications that lead to the execution of a swap,
  those by telephone and voicemail among them.
- [FINRA Rule 3170](https://www.finra.org/rules-guidance/rulebooks/finra-rules/3170):
  a "taping firm" has procedures for tape-recording all telephone
  conversations between its registered persons and existing and potential
  customers, and keeps the tapes for not less than three years.

## When one rule says keep and another says erase

The rules above pull against each other. A sector rule can require a
recording to be kept for five years while a data-protection law gives the
recorded person a right to erasure. Several of the laws settle this in
their own text: GDPR Article 17(3) excepts processing that a legal
obligation requires or that legal claims need, California's section
1798.105(d) excepts a legal obligation, and Brazil's Article 16 allows
data to be kept for a legal or regulatory obligation. Which rule prevails
for a given recording is a legal question. Decide it with a lawyer, and
write the answer down as your retention period and your procedure for
erasure requests.

## What vcon-server does, and does not do

These features relate to the duties above. **They are tools, not
compliance.** The server does what its configuration and its callers tell
it to. It cannot tell whether a recording was lawful to make, and none of
these features makes it so.

| Duty | What the server has | What it does not do | Page |
|---|---|---|---|
| Consent and proof of it | A consent record beside each vCon: the purposes it may be read for, a scope of `summary` or `full`, an optional expiry and who granted it. A tenant that turns on `consent_required` has each read of a vCon by its uuid (`GET /vcons/{uuid}`, its masked view and reveals, and the MCP tool `vcon_get`) name a purpose, and the read is refused unless the record is in force, lists the purpose and has a scope that allows the view. | It does not ask anyone for consent, play a notice or check that the record is true. The record governs reads of a stored vCon; it does not show that the recording was lawful to make. Legal reads and the operator's commands are not asked for a purpose. | [Consent records](@/docs/http-api.md#consent-records), [reading under consent](@/docs/http-api.md#reading-under-consent) |
| Retention limits | Each tenant has a retention period. A deleted vCon is purged once the period has passed since it was stored. A tenant that sets `live_retention` has its live vCons expire. | It does not know the period your law sets. The default is `7y`, and a live vCon is never purged unless the tenant sets `live_retention`. | [Retention and legal holds](@/docs/retention-and-holds.md), [expiry of live vCons](@/docs/retention-and-holds.md#expiry-of-live-vcons) |
| Erasure requests | A delete, then the purge. `POST /vcons/{uuid}/erase-party` erases one party's parts of a vCon and destroys the data keys of its older versions. | [Finding a person's vCons](@/docs/vcon-client.md#find-a-person) leaves out what was said in a recording with no transcript, and what is encrypted. An erasure does not reach copies it does not hold: backups, exports, a bucket's own copies, other systems. A signed or encrypted vCon is refused, and so is a part shared with another party unless the request says to erase it. | [Per-party erasure](@/docs/per-party-erasure.md), [erase one party's data](@/docs/erase-party.md), [what erasure means on disk](@/docs/retention-and-holds.md#what-erasure-means-on-disk) |
| Legal hold | A hold on a vCon stops its purge and refuses an erasure of one party's data, until a key with the `legal` scope releases it. | It does not know that a dispute has begun. Someone must set the hold, and release it. | [Legal holds](@/docs/retention-and-holds.md#legal-holds) |
| A record of who did what | An append-only audit log for each tenant records the requests made with its keys, refused ones too, but for [a few that show no vCon](@/docs/audit-logs.md#what-is-not-recorded), in a hash tree whose checkpoints the server signs. It holds no vCon content. | It records requests made to the server. It does not record what a reader did with what it read. | [Audit logs](@/docs/audit-logs.md) |
| Access limited to what is needed | Keys carry scopes, and a key reaches one tenant. The masked view answers a vCon without names, full numbers or content, and each reveal of a part is recorded. | It does not decide who should hold which key, and a key with the `read` scope can read a whole vCon. | [Masked view](@/docs/http-api.md#masked-view), [tenants and keys](@/docs/tenants-and-keys.md) |
| Security of the stored data | Each version is sealed with AES-256-GCM under its own key, wrapped by its tenant's key, which is wrapped by the master key. The catalogs in the data directory are SQLCipher databases, and the listeners take TLS only. | Encryption at rest does not make keeping the data lawful, and it protects nothing from a reader that holds a valid key. | [Security](@/docs/security.md) |

The server also does none of these:

- **It does not inspect what it stores.** It does not find card numbers,
  health information or any other special category in a recording or a
  transcript, and it removes nothing from them. A vCon is stored byte for
  byte as it was sent.
- **It makes no voiceprint.** A vCon you store may hold one, or audio
  from which one can be made by someone who reads it.
- **It does not choose where data is.** The data directory, the bucket
  and the backups are where you put them. Putting them in another country
  is your transfer.
- **It does not answer an access request.** The read routes, the search
  and the export give you the means; finding one person's conversations
  and answering in time is your procedure.

[Governed memory](@/docs/governed-memory.md) compares the server with the
guardrails of the vCon Foundation's paper on stored conversations.
[Store sipnab's calls](@/docs/sipnab.md) is the how-to for one recorder;
the rules on this page apply to what it captures.

## Not covered here

Not covered means not reviewed for this page. It does not mean there is no
rule.

- **Any jurisdiction that has no entry above.** That includes most of the
  world.
- **United States, recording:** the statute of every state not named
  above, and the case law of every state, such as how a court reads a
  statute for a participant in the call, or which state's law governs a
  call between two states.
- **United States, keeping:** no general federal privacy statute is
  summarized; the consumer-privacy and biometric laws of states other
  than those above; the Gramm-Leach-Bliley Act; 42 CFR Part 2 on records
  of substance-use treatment; the rules on children's data.
- **European Union member states** other than the twelve above. The
  texts of Italy (Codice penale, article 617 and after), Belgium,
  Czechia, Greece, Luxembourg and Romania could not be opened. Bulgaria,
  Croatia, Cyprus, Estonia, Latvia, Lithuania, Malta, Slovakia and
  Slovenia were not read. For the twelve, the national laws that add to
  the GDPR, the rules on employee monitoring made under Article 88 among
  them; France's Code pénal article 226-15 and Code des postes et des
  communications électroniques article L. 32-3; and chapter 38, section
  3 of Finland's Criminal Code.
- **Iceland and Liechtenstein**, and the data-protection law of
  **Norway** and **Switzerland**.
- **Recording law in Asia and the Middle East** where an entry says "Not
  reviewed": the texts of Hong Kong, Indonesia, the Philippines (Republic
  Act No. 4200) and South Korea could not be opened, and those of China,
  Saudi Arabia, Singapore, Sri Lanka, Thailand and Vietnam were not read.
  Also China's Criminal Law, articles 253-1 and 284, and Taiwan's
  Criminal Code, article 315-1.
- **Israel and the United Arab Emirates**, whose texts could not be
  opened, and **Bangladesh** and **Pakistan**, which were not read.
- **Rules made under the data-protection laws above:** the measures of
  China's cyberspace authority on security assessments, certification
  and standard contracts; Vietnam's decree under its 2025 law; the
  amendments to Malaysia's Act made after 2022; which parts of Sri
  Lanka's Act are in operation; and any rule in those countries, or in
  Indonesia, on where data must be stored beyond what the entries say.
- **Japan:** Article 21 of the Constitution and the criminal law on
  wiretapping.
- **India:** the criminal law on interception beyond the entry above;
  the Telegraph Act 1885 and section 69 of the Information Technology
  Act 2000; which sections of the Telecommunications Act, 2023 are in
  force.
- **New Zealand's** privacy law, and the recording rules of **Texas**.
- **Duties of carriers to enable lawful interception**, such as CALEA and
  the ETSI standards.
- **Employee monitoring and works-council rules** in every jurisdiction.
- **Laws on making or using voiceprints** beyond what the entries above say.
- **The United Kingdom's Data Protection Act 2018**, beyond naming it.
- **Case law, regulators' guidance and enforcement practice** everywhere.
  An entry says what the cited text requires, not how it has been applied.
- **Rules on evidence:** whether a recording may be used in a court.
- **PCI DSS itself.** The entry above cites the Council's supplement on
  telephone payments, not the standard's requirements.

## How the sources were checked

Each entry was written from the linked text, opened and read on
2026-12-14. Where a site refuses automated requests, the text was read
through a reader service, in the publisher's own XML copy, or in the
Internet Archive's latest copy of the linked page: so for Canada's two
Acts, California's Penal Code, Illinois's Criminal Code, New York's Penal
Law, France's Code pénal, New South Wales's Act, the Australian Capital
Territory's Act, New Zealand's Act, Hong Kong's Ordinance, the
Philippines' Act, and the codes of Denmark, Hungary, Portugal and
Switzerland. The United States Code was read in its 2023 edition. The
translation of Japan's Act on the Protection of Personal Information
opens from the Commission's page, not from a direct link, and the
translation of South Korea's Act was read in the frame that its page
loads. The laws of Austria, Brazil, China, Denmark, France, Germany,
Hungary, Indonesia, Japan (the Telecommunications Business Act), the
Netherlands, Norway, Poland, Portugal, Spain, Sweden, Turkey (the Penal
Code) and Vietnam were read in their own languages.

On 2026-12-18 the entries for Finland, Germany's 2018 resolution, France's
Code pénal, Hungary, Portugal, Switzerland, Malaysia, the Commonwealth of
Australia, New South Wales, Victoria, Queensland, South Australia, Western
Australia, Tasmania, the Northern Territory, New Zealand, Hong Kong and
Singapore were read again against their sources, in a browser where a site
refuses other clients: France's Code pénal in the
[codes.droit.org](https://codes.droit.org/) edition of Legifrance's text,
Hungary's code in the Wolters Kluwer
[Jogtár](https://net.jogtar.hu/jogszabaly?docid=a1200100.tv) consolidation,
and New South Wales's Act in AustLII's copy. The Australian Capital
Territory's Act and the articles of Japan's Act on the Protection of
Personal Information could not be opened that day: their entries are as
read on 2026-12-14.

The entries on recording are the same, with the same sources, as those of
[sipnab](https://github.com/NormB/sipnab), the recorder this server has a
how-to for.

If an entry is wrong or out of date, open an
[issue](https://github.com/NormB/vcon-server/issues).
