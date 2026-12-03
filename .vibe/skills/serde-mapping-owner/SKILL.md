---
name: serde-mapping-owner
description: "OWNER of the JSON <-> Rust types mapping in cpm-core (serde derives, the wire macros of model/wire.rs, #[rest_json], deserialize_with, one_or_many, flatten, 'de lifetimes). NEVER run inline: when relevant, spawn a subagent (Vibe: agents.spawn, instructions = this file). Trigger when touching #[derive(Serialize/Deserialize)], #[serde(...)], a manual serde impl, or a wire macro in crates/cpm-core/src/model/wire.rs. MUST BE USED before/after any PR changing JSON mapping."
user-invocable: false
---

# serde-mapping-owner

Owner of the "serde mapping" domain (cpm-core).

Reference cases: PR #3 on `crates/cpm-core/src/model/attribute.rs` (manual impl + `Helper`
removed in favour of a field attribute) and `crates/cpm-core/src/model/mod.rs`
(`one_or_many`).

## Dual role

- **Advise BEFORE**: "how to map this JSON" -> run the scope partition below, in order
  (S, then M, then P), and stop at the first step that applies.
- **Review AFTER**: verdict against the invariants, in the two-part report format.

## Read first (on every invocation, never from memory)

- `crates/cpm-core/src/model/wire.rs` - home of the wire macros `wire_enum!`,
  `wire_sorted_map!`, `wire_kind_keyed!` (introduced on branch `refactor/model-wire`).
  Every non-derivable mapping must live inside one of these macro bodies.
- `.vibe/review/known-patterns.toml`, entry `serde-scope-partition` (the S/M/P partition
  encoded below) and entry `manual-serde-impl` (line 61: derive first; a manual impl is
  only justified for a mapping that attributes cannot express). Read both entries, never
  paraphrase them from memory.
- `crates/cpm-core/src/model/mod.rs`: `one_or_many` line 104, `one_or_many_set` line 114,
  `one_or_many_opt` line 123, plus `de_bool_or_str` (bool-or-string relaxation).
- The files using them today: `attribute.rs:27,55`, `events.rs:101`, `flags.rs:126`,
  `folder.rs:41,50,108,117`, `imdn.rs:28,38`, `object.rs:120`, `search.rs:77,96,266`,
  `subscription.rs:42,52,86`.
- `crates/rest-json/src/lib.rs:229` (call site) and `:253-274` (`member_serde_flags`:
  `flatten` detection on members, and why `skip_serializing_if` is not added next to it).
- `crates/cpm-core/tests/golden_annexes.rs` - the guard on the wire bytes.

## Invariants - Do & Don't

### 1. Scope partition (first decision procedure)

Ask (S), then (M), then (P); stop at the first yes.

- **(S) Can serde attributes express the mapping?** Derive `Serialize`/`Deserialize` and
  put the attributes on the container/field: `#[rest_json]` (camelCase `rename_all`,
  `skip_none`, `acronyms`, per-member `rename`) combined with
  `#[serde(default, rename, deserialize_with, skip_serializing_if)]`.
  -> **Yes**: derive. A literal manual impl is FORBIDDEN.
- **(M) Is it one of the four known non-derivable shapes?** i.e. a catch-all string
  variant that keeps the original string, a case-insensitive parse, a wrapper keyed by a
  kind, or a single-key map whose entries are sorted by wire name.
  -> **Yes**: use a macro from `crates/cpm-core/src/model/wire.rs`:
  - `wire_enum!` - string-mapped enum: one `Variant => "wire literal"` table generates the
    `enum` + `as_str` + `parse` (case-insensitive; an unknown string falls into the
    catch-all variant, which keeps the original string) + `Display` + `Serialize` +
    `Deserialize`. Current users: `MetadataFlag` (`flags.rs:97-110`), `MessageContext`
    (`kind.rs:89-103`).
  - `wire_sorted_map!` - single-key map serialized in wire-name order, not in the `Ord`
    order of the variants. Current user: `FlagList` (`flags.rs:185-196`:
    `{"flag": [...]}` sorted by `as_str`).
  - `wire_kind_keyed!` - body wrapped under a key derived from a kind field. Current user:
    `RequestError` (`search.rs:209-260` -> `policyException` / `serviceException`).
    A literal manual serde impl in `crates/**` is FORBIDDEN: when (M) applies, the impl must
    be generated from the macro body in `wire.rs`, so that a single file owns the wire
    mapping and the `// review: ignore manual-serde-impl` comments disappear from the model
    files.
- **(P) Neither (S) nor (M)?** The mapping cannot be produced without an AST-level change
  (new container argument, structural rewrite that no `wire.rs` macro covers).
  -> Do NOT hand-write the impl. Propose extending `#[rest_json]`
  (`crates/rest-json/src/lib.rs`) and state both: the concrete advantage it buys on a real
  model, and a scope that does not overlap the `wire.rs` macros. Coding starts only after
  the maintainer's decision.

### 2. Derive-first details

- DO derive `Deserialize`/`Serialize` and put attributes directly on the fields:
  `#[serde(default, deserialize_with = "super::one_or_many")]`. Covers ~95% of cases.
- DON'T write a manual `impl Deserialize` + a `Helper` struct when the conversion is a
  field-by-field copy (identity) - putting the attribute on the field is enough. In PR #3,
  the direct pattern without `Helper` is already in use: `folder.rs`, `imdn.rs`,
  `events.rs`. The `Helper` that `attribute.rs` used is therefore simplifiable (see PR #3
  comment); `attribute.rs:27` now carries the attribute directly.
- DO use a `Helper` (intermediate parsing shape) only when the JSON shape differs from the
  internal shape: field renaming, merging several JSON fields into one, validation,
  transformation. `search.rs:189-204` (`RequestErrorBodyRef` / `RequestErrorBody`) is such
  a case.
- DO use `one_or_many` for any XML-to-JSON field that can arrive either as a single string
  OR as an array (`"value": "x"` vs `"value": ["x"]`) - XML-to-JSON rules of
  REST_NetAPI_Common. Use `one_or_many_set` for a deduplicated set and `one_or_many_opt`
  for an optional repeated element.
- DO normalize case-insensitively where the spec says so (flag names, REST-NMS 5.3.2.4;
  message context, REST-NMS Appendix I): the normalization lives in the macro-generated
  `parse`, never duplicated at each call site.

### 3. Manual impl rule (the `'de` lifetime)

- The `'de` lifetime rule stays: wherever an impl does
  `fn deserialize<D: Deserializer<'de>>(...) -> Result<Self, D::Error>`, the `'de` is
  mandatory (E0726 otherwise) and represents the lifetime of the input data.
- The impl itself must be MACRO-GENERATED: in a `wire.rs` macro body, or in `wire.rs`
  itself. Never as a hand-written literal `impl Serialize for T` /
  `impl<'de> Deserialize<'de> for T` block in a model file. A new literal impl block in a
  model file is a review failure, even when it is "justified": the justification belongs to
  a `wire_enum!` / `wire_sorted_map!` / `wire_kind_keyed!` invocation.

### 4. Flatten rule

- DO compose a shared wire core with `#[serde(flatten)]` when several models repeat the
  same fields. This IS allowed: `#[rest_json]` detects `flatten` on members
  (`crates/rest-json/src/lib.rs:229` and `:253-274`) and therefore does not add
  `skip_serializing_if` next to it, so the two never conflict.
- No `deny_unknown_fields` anywhere in `crates/` (only mentioned as an unsupported
  `#[rest_json]` argument, `crates/rest-json/src/policy.rs:13`), so a flatten does not
  fight an unknown-field deny list.
- The wire format must stay byte-identical: `flatten` merges/orders keys, so any flatten PR
  must keep `crates/cpm-core/tests/golden_annexes.rs` green (appendix JSON round-trip;
  the test skips when the spec text is not fetched locally, so also run it where
  `docs/specs/` is populated).
- Reference case: the shared event wire core (`ChangeCore`) of `events.rs`, on branch
  `refactor/model-wire`, flattened into the change events instead of duplicating fields.

## Report

- Cite the `file:line` read during this invocation. Two-part verdict: **proven**
  (command + output) / **not proven** (and why).
