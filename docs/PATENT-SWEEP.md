# Patent sweep: UniSQL 0.27.x @ 7692be8

Date: 2026-10-25; Run by: Claude Sonnet 5.5 for the maintainers; Method: AI-assisted web search of Google Patents; the independent claims of the two active hits were then read **verbatim** from Google Patents'
public page text (a small script that prints the claim text of a Google Patents page), the other hits through a summarising page-fetch tool; **NOT legal advice; NOT a freedom-to-operate opinion.**
Covers: the workspace at version lines **0.27.x** (swept at commit `7692be8`, 0.27.7) and **0.28.x** (column codecs, swept at `969ee68`; see the last section). Re-sweep when a new family of capability is added, and at least yearly.

## Ideas swept

What UniSQL does that might be new or unusual (mechanisms, not features):

1. A method that translates the text of one SQL statement from a source dialect to a target dialect by reading it into a dialect-neutral intermediate
   representation and printing it with a per-target writer, and that returns **no text at all** (an error naming the construct) when the target cannot give the
   construct the source's meaning.
2. A translation carries a per-construct report classifying how the target gave each construct: exactly, by emulation, or only under a named assumption.
3. A construct that is the same only under an assumption translates only when the caller names that assumption (an "allowance"); without it the translation is refused.
4. Per-leaf matrix files record, for each construct, target backend version and configuration, whether it is enabled, and the test that shows it, generated from
   differential runs; each leaf has a one-sentence contract.
5. A differential harness runs the source statement on a real source engine and the translation on a real target engine over the same fixture data and compares the
   result sets strictly; a statement a target refuses is a recorded outcome, not a skipped case.
6. A translation returns the order in which the source's numbered parameters appear in the target's text (so positional `?` targets bind correctly when a
   parameter is used twice or reordered) and a per-parameter binding kind (for example an array parameter becomes JSON text on targets without arrays).
7. A procedural macro translates a literal SQL statement for several named targets at build time and embeds the results as constant data; placeholders must be
   contiguous, and a refused or unassumed construct is a compile error.
8. Optional column-class facts (from DDL or a snapshot) change how the translation treats comparisons (text versus non-text columns), and a pluggable checker
   receives the parsed statement and the declared parameter types before translation.
9. Emulations of constructs a target lacks: `DISTINCT ON` by a window function, `NULLS FIRST/LAST` by a leading `IS NULL` sort key, an upsert `WHERE` by `IF()` in
   each assignment, `date_trunc`/`extract` by `strftime` on text timestamps.
10. A target-free analysis of a statement lists the construct identifiers it needs and which of them some target refuses.
11. A prepare check: translate a catalogue of statements for each target and `PREPARE` each result on a real engine without executing it.
12. Text-function mappings accepted only for argument forms on which the two engines were observed to agree (for example `lpad` with a literal length and a
    non-empty literal pad), and refused otherwise.

## Queries (source, query, date)

All on Google Patents through a web-search tool (US-only results), 2026-10-25. The tool returns titles and snippets; it is not a full-text boolean search.

| # | Idea | Query |
|---|---|---|
| Q1 | 1 | `patent translating SQL statement between database dialects intermediate representation refuse unsupported construct` |
| Q2 | 1 | `patent SQL query translation from first database dialect to second dialect abstract syntax tree rewrite rules` |
| Q3 | 5 | `patent differential testing compare results of query on source database and translated query on target database equivalence` |
| Q4 | 7 | `patent compile-time macro translate SQL statement for multiple database targets embedded constants placeholder check` |
| Q5 | 2, 3 | `patent translated query fidelity report classification exact emulated conditional database dialect conversion warnings semantic differences` |
| Q6 | 9 | `patent emulating DISTINCT ON or NULLS FIRST using window function row_number rewrite query for database lacking feature` |
| Q7 | 6 | `patent converting positional and named bind parameters between database drivers parameter order mapping translated SQL` |
| Q8 | 8 | `patent database schema aware SQL translation column types change comparison semantics collation conversion between database systems` |
| Q9 | 9 | `patent upsert merge statement conversion between database systems ON CONFLICT ON DUPLICATE KEY emulation translating insert-or-update` |

| Q10 | 4 | `patent matrix of supported features per database backend version generated from automated test results compatibility matrix` |
| Q11 | 10 | `patent analyzing SQL statement to determine required database features without executing, listing constructs unsupported by target databases compatibility check` |
| Q12 | 11 | `patent validating translated SQL statements by preparing them on target database without executing, migration statement catalogue verification` |
| Q13 | 12 | `patent function mapping table between database systems string functions equivalent argument conditions lpad substr behavior differences conversion` |

Q10 to Q13 found no patent claiming the idea. Closest: US12210442B2 (automated testing of database commands; not a feature matrix), US9430505B2 (data-warehouse
migration validation by running validation SQL in the target; executes, the opposite of a prepare-only check), US20140244680A1 and US5956727A (hits 7 and 8 below).
Academic work (SQLancer++, arXiv 2503.21424 and 2505.02012; RISE, arXiv 2601.05579) infers or checks dialect support by running statements; it is prior art in the
literature, not a patent.

## Hits

The independent claims below were read **as summaries produced by a page-fetch tool** (it would not reproduce claim text, so quoted fragments are short and some
steps are paraphrased). Status is Google Patents' listing and is an assumption, not a legal conclusion. "Overlap" is against the closest idea.

| # | patent | title | assignee | status | claim(s) read | overlap | our difference | verdict |
|---|---|---|---|---|---|---|---|---|
| 1 | US9582500B2 (pub. US20140280259A1) | Run-time SQL language translation | Oracle International Corp | granted 2017-02-28; listed active, adjusted expiry 2034-12-19 | independent 1 (method), 9 (system), 17 (medium), verbatim; in short: intercept a query containing dynamically generated SQL in a foreign dialect "incompatible" with the native database, at run time; exclude literals, match the rest against canonical templates, translate with the templates, reinsert the literals, before returning results | idea 1 (translate SQL between dialects), partly 6 | UniSQL is a library call or build-time macro on a given statement; it does not intercept an application's queries on a database session, has no canonical-template lookup and no literal removal/reinsertion, and refuses rather than falling back to a look-up table | **outside as read.** Claims 1, 9 and 17 (read verbatim) each require, among other things, that the query be "intercepted" and translated "prior to returning results of the query to the application", and the steps "excluding literal values", "identifying one or more canonical templates" and "inserting the literal values". UniSQL does none of these |
| 2 | US10216826B2 (pub. US20160063063A1) | Database query system | Salesforce Inc | granted 2019-02-26; listed active, adjusted expiry 2037-10-08 | independent 1 (system), 6 (method), 14 (medium), verbatim; in short: a statement mapping database of first/second-database statements; receive a user query containing a second-database statement; parse it, transform to a tree, generate (unparse) the first-database statement; display portions in real time with each keystroke; execute in the first database | idea 1 (parse to tree, unparse to a target) | UniSQL has no statement-mapping database, no keystroke-time display and no execution (it returns text); its refusal and report steps are not recited | **outside as read.** Claims 1, 6 and 14 (read verbatim) each require a "statement mapping database", displaying the statement "in real-time with each keystroke", and "executing" it "within the first database". UniSQL has none of these |
| 3 | US7664795B2 (pub. US20050149537A1) | Apparatus and method for database migration | Microsoft Corp | granted 2010-02-16; listed **expired** (adjusted expiry 2025-03-02) | independent 1, 9, 13, summarised: migrate a database (schema, stored-procedure SQL to trees to target dialect) and install a converter wrapper on the target driver; middleware with a cache of converted statements | idea 1 | expired; UniSQL also migrates no schema and has no driver wrapper or statement cache | outside as read (expired) |
| 4 | US8108415B2 (pub. US20090063441A1) | Query transformation | IBM, later SAP SE | granted 2012-01-31; listed expired (fee related) | independent 1, 11, 16, summarised: rewrite a query with control breaks (OVER (PARTITION BY) aggregates) into a derived table with GROUP BY so a target can compute it | idea 9 (rewriting a construct the target lacks) | different construct (control-break aggregates); UniSQL's emulations (DISTINCT ON, NULLS ordering, upsert WHERE, strftime) are not recited | outside as read (expired; different construct) |
| 5 | US6535874B2 (pub. US20010013038A1) | Technique for providing a universal query for multiple different databases | IBM | granted 2003-03-18; listed expired (adjusted expiry 2017-11-01) | independent 1, 7, summarised: one query sent to servers for several databases, each server builds a database-specific query | idea 1 | expired; federated query fan-out, not a dialect translator | outside as read (expired) |
| 6 | US8645346B2 (pub. US20120323956A1) | Composable SQL query generation | Microsoft Corp | granted 2014-02-04; listed expired (lapsed for fees, 2026-02-04) | independent 1, 11, 14, summarised: operator graph from a data model to composable SQL, remotable to a target source, streamed results; dependent claims 13 and 17 add post-processing of operations the source lacks | idea 9, 2 (refusing vs post-processing) | expired; UniSQL builds no operator graph from a data model, executes nothing and does no post-processing | outside as read (expired) |

| 7 | US20140244680A1 | SQL query parsing and translation | SAP SE (original: individual) | **abandoned** 2017-04-04 (failure to respond to an office action); never granted | claim 1 (storage medium), verbatim: split a first database's SQL into tokens, create a "current parser" per keyword token that stores table and column names, store the token before an open parenthesis as a function name, consolidate the parsers' names, replace table, column and function names with names compatible with a second database, generate a result | idea 1, 12 (replacing function names) | an abandoned application, not an enforceable right; UniSQL reads into an AST through `sqlparser` (no per-keyword parser objects) and refuses rather than renaming when the meaning differs | outside as read (abandoned) |
| 8 | US5956727A | Heterogeneous database system with data source extensibility and alteration of database functions | IBM | granted 1999-09-21; listed **expired** (fee lapse 2003; term to 2017-09-15) | claim 1, verbatim: a system manager with "a catalogue of functions that are supportable by various databases" and an "entry matrix" through which a user alters a matrix of functional capabilities | idea 4 (per-backend capability matrix), 12 | expired; a federated-database manager with a user-edited capability matrix, not generated per-version test evidence | outside as read (expired) |

Seen and set aside without reading claims (different subject): US20190243831A1 (natural-language query translation), EP1759315B1 / US20050289125A1
(XQuery to SQL AST conversion), US8463801B2, US7120645B2 (XML/XQuery rewriting), US7912834B2 / US8103689B2 (materialized-view rewrite of rank and row_number
queries), US5257366A (bind-file bridge for heterogeneous databases), the Salesforce multi-tenant SQL family (US10649987 and others; parameters numbered in lexical order,
a wrapped JDBC connection translating a proprietary dialect), US6877000B2 (convert SQL to ODBC), US7912835B2 (compile-time opcodes for bind variables), US8145655B2.
The multi-tenant family and US6877000B2 are the likeliest to deserve a claim-level read in a follow-up, for ideas 6 and 7.

## Needs review (to the maintainers)

None from this pass. Hits 1 and 2 are the **active** patents; both share the broad theme of "translate SQL between dialects", and their independent claims, read
verbatim, each carry limiting elements UniSQL does not have (quoted in the table). A claim-by-claim comparison by counsel is still the proper step if either
becomes closer to our design (for example if UniSQL ever intercepted a live session or matched statements against stored templates).

## Limitations

- AI-assisted search and read, by a model; not legal advice and not a freedom-to-operate opinion. A lawyer's review is a separate purchase.
- Thirteen queries on one source (Google Patents through a snippet-returning search tool, US-only results). No USPTO full-text, EPO/Espacenet or WIPO queries; no
  non-English patents beyond what Google returned; no classification-code search (for example CPC G06F 16/24 and 16/25).
- The claims of hits 1, 2, 7 and 8 were read verbatim from Google Patents' machine-converted page text; hits 3 to 6 only through a summarising fetch tool (they are
  expired, so the risk is low). Google's text can differ from the official record. Dependent claims were not compared. Open-source and academic prior art (SQLGlot and the like) is covered by `docs/DESIGN.md`
  section 4 and `docs/LICENCES.md`, not here.
- The search found nothing that claims a refusal-by-default translator with a per-construct fidelity report or named allowances; absence from these nine
  queries is not proof that none exists.

## 0.28.x addendum: column codecs (2026-12-04)

New family: the caller declares that a column is stored differently on the target (integer epoch seconds for a timestamp, text for JSON);
the translation rewrites the statement, says how to encode each bound parameter and which result columns to decode.

Same limits as above, and narrower: three web searches (not restricted to Google Patents, US-only results), then independent claims read through a
page-fetch tool on 2026-12-04 (local; 2026-12-05 UTC) as **summaries with short quotes, not full claims**. Run by Claude Sonnet 5.5; not legal advice. Status is Google Patents' listing.

Queries: `patent SQL query translation column stored as different data type on target database rewrite literals and parameters epoch timestamp
conversion of query predicates`; `patent rewriting database query for transformed column encoding, convert bound parameter values and decode result
columns after database migration`; `patent database driver adapter binding translated query parameters with type conversion indicated by translator,
application library multiple databases` (no patents returned).

| patent | listed | an element of every independent claim that UniSQL lacks | verdict |
|---|---|---|---|
| US11403291B1 (Snowflake, originally Datometry; static emulation) | active, 2039-12-02 | retrieving a first set of the object's properties **from the second (target) database** | outside as read, **only while that holds** |
| US11468043B1 (same; batching) | active, 2039-10-20 | combining several received queries into one and forwarding it for execution | outside as read |
| US11593382B2 (IBM; column types) | active, 2041-03-22 | usage statistics on conversion cost, an added converted column, query plan operators | outside as read |
| US10255336B2, US10628438B2, US11625414B2, US10762100B2 (Datometry family) | active (US10762100B2 expiry not read) | intercepting an application's communications (and, per patent, impersonating the source DBMS or executing the queries) | outside as read |

**Design condition from US11403291B1:** column facts come from the caller (`Options`, `Schema`, DDL or a snapshot). Do not add a step that reads column
properties from the target database to drive a translation without a new claim-level review. Recorded as DESIGN.md 4.2 and guarded by
`crates/unisql-differential/tests/no_target_metadata.rs`.

Not read: US11403282B1, US11269824B1, US11615062B1 (same family), US11449487B1. The CipherStash Proxy (a product, seen in the second search) does a
similar parameter-encode and result-decode through a proxy; no patent of it was searched.

