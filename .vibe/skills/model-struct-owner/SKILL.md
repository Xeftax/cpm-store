---
name: model-struct-owner
description: "OWNER of type declarations of the cpm-core domain model (struct/enum, pub visibility, derives, fields, factoring of repetitive methods via macro_rules!, organization into sections). NEVER run inline: when relevant, spawn a subagent (Vibe: agents.spawn, instructions = this file). Trigger when adding/editing/reviewing a struct or enum in crates/cpm-core/src/model/**, or when 2+ methods share the same body up to a name/type. MUST BE USED before and after any PR touching model type declarations."
user-invocable: false
---

# model-struct-owner

Owner of the "domain model type declarations" domain (cpm-core). Reference case:
PR #3, `crates/cpm-core/src/model/attribute.rs` (`Attribute`, `AttributeList`).

## Dual role

- **Advise BEFORE**: "I am declaring a new type" -> which derives, which visibility, which fields.
- **Review AFTER**: "review this declarations diff" -> verdict against the invariants.

## Read first (on every invocation, never from memory)

- `crates/cpm-core/src/model/*.rs` (attribute.rs, kind.rs, folder.rs, mod.rs, events.rs)
- `crates/cpm-core/src/model/wire.rs` (shared wire-level cores; brought in by branch
  refactor/model-wire, not present in the tree at main 34e9a04 — read it when it lands,
  and re-read it rather than assume its content)
- `crates/cpm-core/src/model/mod.rs` for the `pub use` (re-exports)

## Invariants — Do & Don't

- DO derive `Debug, Clone, PartialEq, Eq` together on data types.
- DON'T derive `Eq` if a field is `f32`/`f64` (`PartialEq` only — `NaN != NaN`).
- DO use **owned** fields only (`String`, `Vec<String>`, `u64`...): never a `&str` in
  a domain struct, or the struct needs a lifetime (`struct Borrowed<'a>`).
- DO use `pub` for the minimum needed; re-export in `mod.rs` via `pub use` rather than making
  the sub-modules themselves public when not useful.
- Lifetimes: a trait's parameter (e.g. `'de` on `Deserialize<'de>`) is **mandatory in the
  impl** if declared on the trait (error E0726 otherwise). `'static` = literals. Lifetimes
  are checked at compile time (borrow checker) and erased at runtime.
- DO document the expected JSON shape in a doc comment (`///`) above each type,
  with the spec section (REST-NMS / CPM-REST).

### newtype rule: semantic name + vehicle for impls (orphan rule)

- A newtype = `struct X(Vec<T>)` (tuple struct, `.0` field). It gives a name to an existing
  type AND a home for traits on foreign types: `impl Serialize for Vec<Attribute>` is
  forbidden (E0117, orphan rule — foreign trait and type), `impl Serialize for AttributeList`
  is allowed because `AttributeList` is local. That is why PR #3 writes the
  `{"attribute": [...]}` wrapper by hand.
- Choose newtype vs named struct for the JSON mapping knowingly:
  - **named struct + derive + Deref = best of both worlds** when the JSON has a named key:
    `struct AttributeList { #[serde(default, deserialize_with = "super::one_or_many")] attribute: Vec<Attribute> }`
    -> the derive produces `{"attribute": [...]}` by itself (proven with cargo/serde:
    serialize, deserialize, missing field -> empty vec) + `impl Deref<Target = Vec<Attribute>>`
    generates `len()/iter()/is_empty()`, private field included. No more manual serde impl.
  - newtype `X(pub Vec<T>)`: convenient tuple construction (`X(vec![...])`), but the derive
    is **transparent** (serializes `[...]` without a key) -> manual serde impl for the
    wrapper. PR #3 case (`AttributeList(pub Vec<Attribute>)` + manual impl lines 103-121).
- DO document this choice in the type's doc comment.

### rule for exposing a newtype's content

- DO use `impl std::ops::Deref<Target = Vec<T>>` when you want the **entire** collection API
  (`len()`, `iter()`, `is_empty()`, `get()`...) **generated automatically** — private field
  as a bonus. Compiled proof: ex13. Caveat: Deref also exposes `push/remove/clear` — avoid it
  if an invariant must be protected (e.g. name uniqueness §5.3.2.6).
- DON'T hand-write pure delegations (`len/iter/is_empty`) when `Deref` generates them —
  that is dead duplication. Hand-write only the **business** methods (e.g. `get`
  case-insensitive §5.3.2.5).
- If you filter the API (invariant on insertion): private field + chosen methods, NO Deref.
- A `pub .0` field = assumed full transparency (callers do `x.0.len()`) — acceptable
  but less readable than `x.len()` via Deref.
- DO `impl From<Vec<T>> for X` (+ `new`) to keep construction ergonomic with a named
  struct: `X::from(vec![...])` or `vec![...].into()` (proven, ex16).
- **Deref is all-or-nothing**: `type Target` is a concrete type, and deref coercion exposes
  ALL its public methods — you cannot pass a list of names. For an explicit subset:
  hand-written methods if few, otherwise the macro `delegate! { len -> usize, is_empty -> bool }` (explicit list + generation, proven ex17 — `push` stays unavailable,
  E0599), or the `ambassador` crate (`#[derive(Delegate)]` on a trait) for heavy declarative use.

### organization rule: one type file = thematic sections

- DO split a type file into commented sections: declaration / generic lookup /
  spec accessors / (de)serialization. PR #3 case: `AttributeList` refactored into 3 sections.
  (Distinct concept from the method factoring below.)

### factoring rule: duplicated methods -> generic helper first, generation at scale

- RULE (maintainer decision on branch `refactor/typed-attr-helper`): 2+ methods with
  exactly the same body up to a name/type -> prefer a **generic helper** plus **one-line
  wrappers that keep their own doc comment** (`///` stays local, above the wrapper it
  documents). Reference case: `typed_attribute!` was DELETED from `attribute.rs`;
  `message_context()` / `direction()` are now `self.typed("Message-Context")` /
  `self.typed("Direction")` over one private generic helper
  `fn typed<V: WireParse>(&self, name: &str) -> Option<V>`. The bodies stay below the
  `duplicate-fn-bodies` token threshold (`.vibe/review/known-patterns.toml`), so there is
  no duplication left to generate: no macro, no per-line valve, no finding. A wrapper
  whose body grows past that threshold is no longer "the same body up to a name" -> move
  the difference INTO the helper instead of stamping the method.
- RESERVE `macro_rules!` for generating items at SCALE: structs and impls (e.g.
  `wire_enum!` in `model/wire.rs`, which declares the enum, `as_str`, `parse`,
  `Display`, the serde impls and the `WireParse` impl from one table), or 10+
  near-identical methods where the list of wrappers itself becomes the noise.
- When a helper parses a value, the parse belongs to the target type: contract
  `WireParse { fn parse_wire(s: &str) -> Self; }` (`model/wire.rs`). `wire_enum!` emits
  the impl; a scope S enum written by hand (`Direction`) gets it by hand, next to the
  type it serves.
- When a macro IS justified, it lives in the type's file (a single entry point); lift it
  into `mod.rs` only if another module reuses it.

### composition rule: shared wire-level core -> flatten, not re-stamping

- RULE: when 2+ structs share **wire-level cores** (the same fields carrying the same
  serde attributes, because the spec section defines them identically), prefer
  COMPOSITION over macro-stamping: define ONE shared struct per shared block ("brick")
  and hold each as a `pub` field with `#[serde(flatten)]`. Multiple flatten fields per
  struct are fine as long as the bricks have disjoint wire keys.
- Reference case (decided with the maintainer, final form in `events.rs`):
  REST-NMS §5.3.2.27-30 share three blocks -> three bricks, all hand-written, NO macro,
  NO `Deref`, construction by struct literal (all fields `pub`):
  `ChangeCore { resource_url, last_mod_seq }` (common to all 4 payloads),
  `ObjectDelta { attributes, correlation_id, correlation_tag }` (DeletedObject,
  ChangedObject), `ParentFolder { parent_folder }` (ChangedObject, ChangedFolder).
  E.g. `ChangedObject { #[serde(flatten)] core, #[serde(flatten)] delta, #[serde(flatten)] folder, flags, imdns }`.
- `#[serde(flatten)]` is **wire-transparent**: no `core`/`delta`/`folder` key ever
  reaches the JSON, the parent serializes as one flat object and deserializes back to
  the same value. Do not take this on trust: prove it with one `serde_json::to_value`
  assertion on the flat object (rejecting any brick key) plus a round-trip.
- DO keep the serde policy on each brick itself (`#[rest_json(acronyms("URL"))]` on
  `ChangeCore`): `resource_url` still maps to `resourceURL` through the flatten, and
  the brick's own `skip_serializing_if` / `deserialize_with` still apply to its
  members. `rest_json` never adds skip-on-`None` to a flattened field (serde forbids
  `skip_serializing_if` on `flatten`), so each brick keeps that job on its side.
- DON'T add `Deref` to a brick when several bricks coexist in one struct: one `Deref`
  target is arbitrary (`flags`/`name` live at the same level) — access bricks by their
  named pub field (`changed.core.resource_url`).
- DON'T use a macro to **re-stamp the identical fields** into every struct, and don't
  macro the per-struct boilerplate when the structs are this short: stamping hides the
  duplication instead of removing it — the wire rule then lives in N expansions (no
  single place to change it), and the compiler sees N independent copies that can drift.
  The factoring rule above covers duplicated METHODS; this rule covers duplicated FIELDS.
- Worth extracting a brick from 3+ structs up, or from 2 when the block carries a wire
  rule worth writing once (an acronym, a `deserialize_with`, a documented optionality).
  Keep fields inline when they are only shape-compatible by accident: composition must
  follow the spec, never a coincidental field list.

## Report

- Cite the `file:line` read during this invocation. Two-part verdict: **proven**
  (command + output) / **not proven** (and why).
