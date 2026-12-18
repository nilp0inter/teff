# Verification and formal model

Teff's verification evidence has five parts: the Lean 4 model and invariant
catalog, Rust property and unit/integration tests, black-box functional
scenarios, fuzz targets with deterministic regression tests, and frontend
tests. `model/INVARIANTS.md` is the authoritative mapping of model support to
guaranteed and unguaranteed consequences; `model/TEST_PLAN.md` and
`model/FUNCTIONAL_SCENARIOS.md` describe property/adversarial oracles and
accepted/unsettled scenarios.

For the commands to run these checks, see [Development](development.md#checks-and-contribution-gates).

## Lean 4 model

Five Lean files live under `model/`:

### `model/Selection.lean`

- Abstract elements `Elem Meta` (`byte`, `marker`, `footnote summary hidden`) and
  public elements `Pub` (`byte`, `marker`, `summary`).
- `B` erases markers and footnotes, retaining ordinary bytes; `publicView`
  retains markers and summaries, dropping hidden `Meta`; `mapMeta` maps hidden
  metadata only.
- Proved theorems: `publicView_mapMeta` (hidden metadata edits do not change
  public view), `B_marker_insert` (inserting a marker leaves body `B` unchanged),
  `B_append`, `B_bytesDoc` (a byte document projects to the same bytes),
  `drop_append_length`, `take_drop_regroup`.
- Guarded backward selection: `guard` abstracts a boundary predicate over bytes
  and offset with zero length always accepted; `selectLast` selects the last `n`
  bytes; `selectPrefix` selects backward from `B(pre)`. `replaceLast` replaces
  the selected suffix only when the current digest equals the expected digest.
- Proved theorems: `selectLast_of_guard`, `selectLast_zero`,
  `selectPrefix_target` (after an arbitrary prefix, selection targets the
  inserted fragment when the guard holds), `replaceLast_match`,
  `replaceLast_stale` (mismatch returns `none`), `replaceLast_none`.
- Limits recorded in `model/INVARIANTS.md`: real UTF-8 boundary validation,
  marker capture, parsing, serialization, and collision resistance are not
  modeled or guaranteed. `Meta`, `Digest`, and the boundary predicate are
  abstract; footnote removal and arbitrary actions are outside the support
  stated for PUB-01/SEL-01.

### `model/Merkle.lean`

- Abstract `LeafPayload (Digest Content)` with `expectedTarget`, `summary`, and
  `content`; abstract `Tree` (`leaf`/`node`), `Input` (`leaf`/`node`), and
  context `Ctx` (`hole`, `left`, `right`).
- `root H` computes an abstract Merkle root for arbitrary hash `H`; `Occurs`
  describes inputs occurring in a tree; `Collision H t u` asserts distinct
  occurring inputs with the same hash.
- `collision_of_same_root`: distinct trees with equal roots imply a collision of
  some occurring inputs in those trees. This is not global injectivity of `H`
  and is not a cryptographic collision-resistance proof.
- `Ctx.plug` and `Ctx.recompute`; `root_plug` proves path recomputation equals
  fixing the context with the updated tree's root. This supports DOC-01's
  unrelated-record/root-preservation and context-path recomputation claims.
- No serialization format, domain tags, SHA-1, signatures, or global document
  root appears in this model.

### `model/Integrity.lean`

- Abstract `Bytes` and `Digest`; `Model.rootOf`; `Record` fields `id`,
  `payload`, `root`, `wellFormed`, `markerOK`, `expected`, `actual`,
  `unresolved`; `Record.intact` checks flags and stored root against
  `rootOf payload expected`; `Record.synced` checks `actual = some expected`;
  `Health::{bad, clean, desync}`.
- `Doc` is `ambiguous raw` or `parsed records structureOK`; `Doc.valid` requires
  structure ok and all records intact; `Doc.hasStale` requires intact but
  unsynced; `State` holds revision and document; `mutate`, `edit` (no sync
  requirement), `apply` (requires sync), `commit` (validity/revision only),
  `Status::{ok, invalid, unreadable}`, `aggregate`/`max`, `fileStatus`,
  `itemStatus`, `ci`, and constructors `cleanRecord`/`badRootRecord`.
- Proved results include: `intact_ignores_actual`, `health_bad_iff`;
  corruption/root mismatch refusal (`corrupt_target_refused`,
  `root_mismatch_refused`, `commit_refuses_corrupt`); unsynced apply refusal
  (`apply_refuses_unsynced`); stale revision no-op (`mutate_stale_unchanged`);
  unrelated record preservation (`mutate_preserves_unrelated`); successful
  mutation increment/replacement/validity (`mutate_succeeds`, `edit_succeeds`,
  `mutate_preserves_valid`, `replace_all_intact`); commit equivalence
  (`commit_some_iff`); ambiguity read-only (`ambiguous_read_only`); structural
  failure refusal; clean/stale CI classification (`fileStatus_false_iff`,
  `fileStatus_true_iff`, `stale_only_warns`, `clean_passes`); CI aggregation
  empty/unreadable/permutation/strict-monotonicity (`ci_empty`, `ci_perm`,
  `ci_unreadable_forces_top`, `aggregate_top`, `aggregate_perm`,
  `itemStatus_strict_mono`, `ci_strict_mono`, `clean_examples_pass`); and the
  concrete witness `edit_succeeds_beside_corrupt`.
- Limits from `model/INVARIANTS.md`: `rootOf` is abstract; parser diagnosis,
  isolation boundaries, repair/recovery, raw-byte handling, and total refusal
  behavior for every branch are not guaranteed. `structureOK`, `wellFormed`,
  and `markerOK` are opaque flags; orphan/duplicate/ambiguous associations are
  not proved beyond them. External comparison mechanics and auto-repair are not
  modeled. No theorem covers actor/channel gates, rollback/audit, recovery
  policy, or content-based staleness.

### `model/Review.lean`

- `History E := E → Prop` (abstract history predicate), `Actor`, `ThreadId`,
  `Occurrence`, `Effect`, `Version`, `Decision::{accept, reject, withdraw}`.
- `merge h₁ h₂ := fun e => h₁ e ∨ h₂ e`; `merge_comm`, `merge_idem`,
  `merge_assoc`.
- `Reply` includes `eventId` to distinguish repeated replies by one actor;
  `Resolution` has `seen : Reply → Prop`; `IsResolved` universally quantifies
  seen replies for the thread. `unseen_reply_reopens` and
  `other_thread_reply_preserves_resolved` prove those behaviors (sharing an
  occurrence does not matter).
- `DecisionEvent { actor, version, decision, seen }`, `Decides`,
  `OnlyDecisionsFor`; `decisions_stay_on_their_version` proves decisions are
  observed only for their exact version under the `OnlyDecisionsFor`
  precondition.
- `RejectedVersion`, `DecidedVersion`, `AcceptsAfter`, `Superseded`;
  `accepted_supersedes_pending` and `superseded_not_rejected` establish derived
  supersession with no rejection; the example `accept_v60_supersedes_pending_v45`
  witnesses the 30→60/30→45 story.
- `IsAccept`, `AcceptedBy`, `AcceptedContributors`, `HasAccepted`;
  `exists_merge_iff`, `accepted_merge_iff`, `hasAccepted_merge_iff`, and
  `merged_contributors` prove contributor union and effect-acceptance split
  across merge.
- `Conflict` requires two distinct accepted effects at one occurrence;
  `SoleApplicable` at most one; `incompatible_acceptances_conflict`,
  `conflicted_no_sole_applicable`, `compatible_sole_applicable_merge`, and
  concrete `reachable_conflict` prove conflict/no-winner and compatibility
  behavior.
- Not guaranteed: actor authentication, counting/identity deduplication,
  signatures, causal order, event multiplicity, independence/common-base
  provenance (caller-supplied and unmodeled), concurrency, automatic winner,
  resolution policy for opposed verdicts, partial overlaps, and cleanup
  timing/retention. Histories are propositions, not finite XML documents.

### `model/Recovery.lean`

- `Mode::{restore, remove, accept}`; `Request { target, mode: Option Mode, actor,
  reason }`; `Request.valid` requires a mode and non-empty actor and reason;
  `Record` has `id`, `payload`, `expected`, `root`, `accepted`; `Record.valid`
  is `intact || accepted`; `Doc` is `ambiguous raw` or `parsed records
  structureOK`; `State` has `revision`, `doc`.
- Ordinary edit `edit` only replaces an intact existing record; `targetGate`
  requires target existence and intactness; `ordinary_edit_never_repairs_corrupt`
  proves corrupt records survive ordinary edits unchanged.
- `recoverRecords` implements `restore` (recomputes the root from existing
  payload/expected and clears `accepted`), `remove` (drops target), `accept`
  (sets target `accepted := true`). `hasCorrupt` requires corruption of the
  target; `recover` refuses ambiguous documents, stale revision, structure
  failure, invalid request, missing mode, or non-corrupt target; it increments
  revision.
- Proved: `ambiguous_cannot_be_recovered`, `missing_actor_refuses`,
  `missing_reason_refuses`, `no_default_mode`, `valid_request_requires_mode`,
  `mode_exhaustion`, membership/validity lemmas, `recover_some_shape`,
  `isolated_recovery_preserves_unrelated`,
  `successful_recovery_of_only_corrupt_valid_commits`,
  `recovery_of_only_corrupt_yields_valid_and_commits`.

Comparison with the concrete implementation (a modeling gap):

- The Lean recovery model has no `ContentToken` precondition; the service
  requires the current token and refuses stale tokens before writing.
- Its `restore` mode recomputes a root from the in-memory payload; the service
  `RestoreFromCommit` instead reads historical bytes from a Git commit and
  overwrites the document after validating them.
- Its `accept` mode marks an `accepted` flag; the service
  `AcceptCurrentBytes` appends a `recover` audit event (id, kind, actor, reason,
  UTC timestamp) and recomputes the root.
- The model does not cover malformed XML, ambiguous-span/clean-reparse format
  checks, audit-event validation/id collision, or the service receipt.
  Those concrete guarantees are covered by format/service tests, not by Lean.

## Invariant catalog and unproven areas

`model/INVARIANTS.md` lists 21 named invariants (PUB-01, PUB-02, SEL-01,
DOC-01, REV-01–REV-05, INT-01–INT-05, CI-01–CI-07); `model/Recovery.lean`
adds the recovery results described above. The explicit "Not verified /
parameters" section states:

- independence and common-base provenance are unmodeled;
- partial overlaps have no overlap relation or ordering model;
- opposed verdicts have no resolution rule;
- publication cleanup has no retention or concurrent timing model;
- parser/renderer correctness is not verified (`Elem`, `bytesDoc`, `Doc`,
  `Bytes`, `Digest`, `Model.rootOf` are abstract; Markdown, UTF-8, parsing,
  rendering, serialization, and viewers are not verified);
- hash collision resistance has no cryptographic proof;
- complete marker + footnote deletion has no detection theorem and snapshot
  comparison is unmodeled;
- Git signatures, commits, authors, trust policy, and historical verification
  are absent from the models;
- structural marker validation is abstract (`structureOK`, `wellFormed`,
  `markerOK` opaque flags).

In addition, the candidate projection law `Q(UI(d,a)) = Q(MCP(d,a))` is not a
Lean theorem; it is supported by both adapters calling the same `teff-service`
operations and by parallel integration tests. The rendering law
`render_v(d) = render_v(P(d))` is not proven for any concrete Markdown viewer;
the public projection is tested as a transformation that removes metadata

blocks while retaining markers/summaries. `B(apply(d,a)) = B(d)` holds for
review-only actions modeled in `Selection.lean`/`Integrity.lean`, not for direct
body edits or arbitrary actions.

## Property tests

`crates/teff-core/tests/invariants.rs` uses `proptest` for core model laws:

- `prop_pub_01_marker_only_projection`, `prop_pub_02_hidden_metadata_only_edit`;
- `prop_sel_01_guarded_splice`, `prop_sel_01_zero_length`;
- `prop_rev_01_exact_version`, `prop_rev_04_union_laws`,
  `prop_rev_04_contributor_union`;
- `prop_doc_01_unrelated_record_preservation`,
  `prop_doc_01_external_insertion_before_selection`,
  `prop_doc_01_merkle_leaves_and_root_changes`,
  `prop_doc_01_all_bound_components_affect_root`;
- `prop_int_03_05_quarantine`, `prop_int_04_desync`;
- `prop_ci_order_and_severity`.

Unit tests in the same file cover UUIDv7 parse/display/validation/order, UTF-8
boundary guards, resolution/reopen/other-thread behavior, supersession versus
rejection, opposed verdicts, conflict/consistent merge, unsettled/refusal
boundaries, draft immutability/idempotence, anchor endpoint shifts, odd/even leaf
counts, marker-move undetectability, apply shifting corrupt/desynced followers,
and open/plain CI acceptance.

`model/TEST_PLAN.md` defines the intended property oracles T-PUB-01/02, T-SEL-01,
T-DOC-01, T-REV-01..05, T-INT-01..05, T-CI-01..07, plus an adversarial
external-edit matrix (B valid edit, C corruption, D desync, S stale revision, O
overlap, U undetectable by current-file check, X conflict) and metamorphic
relations (parse→serialize→parse, metadata-only edit, prefix/suffix edit,
independent thread edit, merge-order permutations, check-order permutations,
strict/default). The tests and fuzz oracles implement many of these oracles;
the matrix itself is a specification of expected classes and mutation rules.

## Format and merge test suites

### `teff-format`

`crates/teff-format/tests/codec.rs` (with fixtures under
`crates/teff-format/tests/fixtures/`) covers:

- strict UUIDv7 validation and canonical round-trip of `valid.md` (body bytes,
  marker offsets, canonical XML, leaf domains, protected leaves, root,
  public Markdown);
- fixture behavior: stale target valid but desync; root mismatch quarantined and
  never legitimized; orphan/duplicate markers invalid and quarantined; malformed
  XML quarantined not repaired; ambiguous boundaries read-only/quarantined;
  attribute-only leakage/public-view hiding and metadata edit effects;
  marker-move between identical fragments undetectable; external insertion
  before selection intact/synced; external Markdown whitespace preserved while
  XML formatting deviation is detected;
- UTF-8 byte counts and split-boundary rejection; Merkle leaves domain-tagged,
  ordered, root-exclusive; shared occurrence; version occurrence/anchor fields
  rooted; consistent marker/definition rename detected by id leaf; immutable
  proposal target fields; `encode` validation of association, event order, body
  prefix; global duplicate event ids; plain Markdown and ordinary footnotes
  untouched; orphan/unsorted definitions; adversarial byte mutation preserving
  raw bytes and never legitimizing corruption; recovery accept/remove and
  refusals; span-bound helpers.

Fixtures in `crates/teff-format/tests/fixtures/` are mirrored for the CLI and
scenario suites under `crates/teff-cli/tests/fixtures/` and
`crates/teff-scenarios/tests/fixtures/`:

`valid.md`, `stale-target.md`, `root-mismatch.md`, `malformed-xml.md`,
`ambiguous-boundaries.md`, `orphan-marker.md`, `duplicate-marker.md`,
`marker-move.md`, `external-whitespace.md`,
`external-insertion-before-selection.md`, `attribute-only-leakage.md`,
`proposal-version.md`, and `shared-occurrence.md`.

### `teff-merge`

`crates/teff-merge/tests/merge.rs` covers independent body edits, identical body
coalescing, body conflict hunks, independent discussion merge, one-sided
summary preservation without invoking the renderer, compatible two-sided event
union with rendered summary, renderer error propagation, summary conflict with
identical events/anchor, event-id collision conflicts, delete-vs-modify,
cleanup-vs-reply classification, typed invalid input errors (orphan, bad UTF-8,
root mismatch), marker movement with valid roots, clean root recomputation,
explicit resolution of body hunks, clean resolution, delete-vs-modify and
marker errors, event-collision resolution preserving both sides' unique events,
summary conflict side selection/root recomputation, marker association
deduplication/deletion, and missing/extra/unavailable plan choices.

## Scenario suite

`crates/teff-scenarios` executes black-box scenarios through the public
service/domain APIs with temporary documents and signed temporary Git
repositories. `crates/teff-scenarios/README.md` maps catalog IDs to test names:

- `scenarios_edit.rs`: A01–A12, A26 (comments, replies, resolve, unseen reply
  reopening, other-thread resolution, suggestions, revisions, accept/reject/
  withdraw, exact-version decisions, overlapping independence, raw preservation
  and public view).
- `scenarios_merge.rs`: A13 (both merge orders for offline incompatible
  acceptances and explicit semantic conflict resolution), A14 (identical
  acceptance contributor union and self-merge no-op).
- `scenarios_integrity.rs`: A15–A18, B01–B06, B07 recovery cases, B08, and B09
  (external target desync; corrupt quarantine with unrelated edit; ambiguous
  read-only; commit/revision/signature; opposed verdict refusal; partial overlap
  refusal; cleanup-vs-reply refusal; merge without provenance refusal; signature
  and whole-pair deletion limits; main-only refusal; restore/remove/accept
  recovery with receipts and refusals; CI aliases/repeated inputs; refusal of
  ordinary operations until explicit recovery commits).
- `scenarios_ci.rs`: A19–A24 (open/pending/plain acceptance, stale warning versus
  strict, multi-file severity/order, invalid metadata categories, unreadable/
  no-input dominance, read-only reporting).

UI/MCP-specific scenario A25 is covered by the opt-in real-UI runner
`crates/teff-scenarios/tests/a25_ui.rs` (`TEFF_A25_UI=1`, WebKitWebDriver
against the real Tauri app) for comment, reply, accept/apply, and signed
snapshot commits, plus the command-wrapper refusal tests in
`crates/teff-scenarios/tests/channels.rs`, rather than stubbed in the scenario
crate. Policy-dependent scenarios assert typed refusals where the policy is
unsettled. `model/FUNCTIONAL_SCENARIOS.md` documents A01–A28, B01–B06, and B08;
the scenario README additionally maps B07/B09 recovery/refusal cases to
scenarios_integrity tests.

## Crate integration tests

- **`teff-core`**: property/unit tests as above; no I/O.
- **`teff-format`**: codec and recovery tests as above.
- **`teff-merkle/tests/merkle.rs`**: digest hex/bytes stability, known SHA-1
  vectors, empty tree domain, one/two-leaf construction, odd promotion, leaf
  order, length prefix ambiguity, leaf/internal node changes, known fixed
  vectors.
- **`teff-service/tests/service.rs`**: comment/reply/resolve/reopen/direct
  edits; exact-version suggest/decide/apply; conflicting acceptances refusal;
  accepted version not applying to changed target; view serialization; stale
  token rejection; quarantine preservation/unrelated edit; ambiguous read-only;
  quarantined body span overlap; lock contention; atomic write failure leaving
  original bytes; CI single/multi/strict/unreadable/plain/order; signed Git
  status/commit/fetch/merge/push and main guards; stale head/document/dirty
  refusal; reject/withdraw; reload observing external edits/token change;
  apply shifting later endpoints; add_suggestion optional comment; reattach and
  prior version preservation; insertion before selection preserving version and
  application; stale suggest refusal while reply/resolve allowed until reattach;
  semantic merge clean signed two-parent commit; body conflict report and
  explicit resolution; two-document atomic resolution; rollback on failure;
  stale guards/invalid requests; recovery restore/remove/accept and invalid
  requests.
- **`teff-git/tests/git_adapter.rs`**: discover/status/stage exact paths; signed
  commit verification and history bytes; revision/merge-base resolution; begin
  merge clean/conflict/in-progress; main/detached refusal; fetch/push/merge
  fast-forward and non-fast-forward; conflicts abort/continue signed. Tests use
  temporary repositories and SSH signing keys.
- **`teff-cli/tests/cli.rs`**: valid file, open/pending, plain Markdown, stale
  warning exit 0, strict failure exit 1, invalid categories with
  location/discussion/reason, multi-file checking/unreadable dominance, no
  arguments invocation error, missing path unreadable, and read-only
  byte/directory snapshot.
- **`teff-mcp`**: server unit tests check the 20-tool inventory, required
  schemas (tokens/actors/HEAD guards/plan maps), read-only annotations, and
  explicit recovery mode deserialization; `tests/handler.rs` covers open/reload
  read-only external edits, review flow, suggestion/reattach/apply, stale token
  structured errors, invalid inputs, check, Git guards, path-keyed atomic
  semantic conflict resolution, and recovery receipts/refusals;
  `tests/stdio.rs` launches the binary and checks initialize/tools/list/tool
  call over stdio.
- **`teff-desktop/tests/commands.rs`**: review command round-trip, suggestion
  and reattach target updates, stale token serializable error code with
  unchanged file, and Git status command on main/errors.

## Frontend tests and checks

`crates/teff-desktop/ui` uses `vitest` and `tsc --noEmit`:

- `recovery.test.ts`: explicit mode required (no default/unknown), request
  building for all three modes with trimmed targets, missing actor/reason/
  target rejection, receipt/quarantine display helpers.
- `rendered.test.ts`: ProseMirror rendered parsing/serialization, source
  mapping, rendered edits to byte edits, UTF-8/UTF-16 conversions, anchor
  resolution, decoration building. `fast-check` properties cover multibyte
  parse/serialize/reparse, body-edit reconstruction, and rejection of UTF-16
  offsets inside surrogate pairs.
- `decorations.test.ts`, `edits.test.ts`, `offsets.test.ts`,
  `semanticPlan.test.ts`, `transactions.test.ts`, and `fixtures.ts` cover
  decoration specs, body edit computation, offset boundaries, semantic plan
  completeness/keys, and editor transaction behavior.

`pnpm typecheck`, `pnpm test`, and `pnpm build` are the frontend verification
commands; `tauri.conf.json` wires `beforeDevCommand: pnpm dev` and
`beforeBuildCommand: pnpm build`.

## Fuzz targets and regression tests

The separate `fuzz/` workspace defines five libFuzzer targets (with `.rs`
wrappers in `fuzz/fuzz_targets/`):

- `format_parse` — `Document::parse` + `assert_format_invariants` on arbitrary
  bytes.
- `fixture_mutation` — decodes a fixture selector/operation/offset/payload and
  runs `check_fixture_mutation` (protected byte hits must invalidate/quarantine,
  untouched roots must not rotate, valid merged outputs stay invariant).
- `service_external` — writes arbitrary bytes to a temp document and runs
  `check_service_external` (open/check classification, token, no writes/inode
  changes, missing-path error).
- `merge_triple` — decodes base/ours/theirs and runs `check_merge_parts` (valid
  inputs must not error; conflict reports non-empty; clean outputs parse valid
  with format invariants).
- `core_history` — decodes versions/events and runs `check_core_history`
  (exact-version decisions, effect/contributor laws, event immutability, union
  laws, common-base checks).

Corpus seed directories under `fuzz/corpus/` contain `format_parse`,
`fixture_mutation`, `service_external`, `merge_triple` (base/ours/theirs and
conflict-kind seeds), and `core_history` seeds (including fixture-derived
valid/stale/root-mismatch/ambiguous/leakage/marker-move cases). Deterministic
regression tests in `fuzz/tests/regressions.rs` cover: all fixtures preserve
parse invariants (deterministic, expected validity, raw preservation, span
bounds, roots, and quarantine rules); valid fixtures mutated at every byte
offset (replace/xor/delete/insert/truncate/end offsets) preserve invariants;
external service mutations never write and classify; format corpus preserves
invariants; fixture-mutation corpus; service-external corpus; merge-triple
corpus never returns invalid clean bytes under valid inputs; core-history
corpus preserves event laws.

`docs/DEPENDENCIES.md` notes the Nix Rust toolchain lacks AddressSanitizer, so
smoke runs used `cargo-fuzz` with `--sanitizer none` and `RUSTC_BOOTSTRAP=1`.
Those smoke runs are not the checked proof; deterministic regression tests are.

## Local verification results

These results describe the latest local run, not a CI run. For results by
revision, see the [CI runs](https://github.com/nilp0inter/teff/actions/workflows/ci.yml).

- All five Lean 4 model files (`model/Integrity.lean`, `model/Merkle.lean`,
  `model/Recovery.lean`, `model/Review.lean`, `model/Selection.lean`) checked
  with Lean 4.35.0 (only existing linter warnings).
- `cargo fmt --all -- --check` passed.
- `cargo clippy --workspace --all-targets --locked -- -D warnings` passed.
- `cargo test --workspace --locked` passed with 261 tests (0 failed).
- `TEFF_A25_UI=1 cargo test -p teff-scenarios --test a25_ui -- --nocapture
  --test-threads=1` passed with 4 real-UI tests.
- Frontend `pnpm typecheck`, `pnpm test`, and `pnpm build` passed; the test run
  reported 111 passed tests.
- Fuzz regression tests passed with 15 tests.
- Clean-copy checks passed for `pnpm install --frozen-lockfile`,
  `pnpm build`, and `cargo check --workspace` after adding `dbus`, `xz`, and
  `librsvg` to the devshell.

## Verification gaps and exact limits

- Lean proofs are about abstract models, not executable Rust or concrete byte
  formats; they do not prove parser/renderer correctness, UTF-8 boundary
  validation, SHA-1 collision resistance, or full recovery implementation.
- The recovery Lean model does not capture content-token checks, historical
  restore-from-commit bytes, audit event shape/timestamp, or format-level
  malformed-XML/unambiguous-span/clean-reparse rules; those rely on Rust tests.
- Whole marker+footnote deletion and identifier-fragment marker movement cannot
  be detected by current-file validation; they are observed only by the
  test-level history oracle in `crates/teff-scenarios/tests/history_oracle.rs`,
  which compares a trusted base blob with the current document. There is no
  Lean history model.
- Git signing identity, key trust, branch protection, credentials, hooks, and
  remote policy are delegated to external Git/config. Teff's own main-only and
  clean-worktree guards are covered by
  `scenarios_integrity::b06_main_only_workflows_refuse_feature_branch`,
  `teff-mcp` handler tests, and `teff-service` property tests using temporary
  local repositories and SSH signing keys.
- The UI/MCP equivalence claim is tested through the paired channel tests in
  `channels.rs`, the opt-in real-UI framework test in `a25_ui.rs` (run in CI
  under Xvfb by the `a25-ui` job), and crate-specific integration tests. It is
  not a formal proof or exhaustive matrix of every rendered control.
- The `TEST_PLAN.md` adversarial matrix and metamorphic relations are normative
  specifications mapped to property, fixture, fuzz, and integration tests;
  individual cells may share one test rather than each having its own.
