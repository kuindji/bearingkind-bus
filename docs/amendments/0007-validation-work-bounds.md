# 0007: Validation steps that pay for their work, and three regex limits

- **Finding:** the M1 core-slice plan, unit 02 (`bkbus-schema`), Sol's code review (`docs/plans/m1-core-slice/reviews/02-sol.md`, findings 1, 7 and 8) and measurements made while fixing finding 1. §6.4 bounds validation at 100 000 steps so that one payload cannot take unbounded time. Under 0004's costs, several keywords charge one step for work that grows with the size of their value or of the instance, and a `$ref` fan-out repeats that step tens of thousands of times inside the budget. Measured on the Rust validator (release build), within the 64 KiB schema limit and with instances under 100 KB:
  - an `allOf` of 12 000 `true` branches applied to each of 30 000 array items: 30 001 steps, 9.9 s (0.34 s after removing allocations; the branches are still read);
  - `required` with 2 000 names, reached 27 000 times through three levels of `allOf` with `$ref`s: 2.3 s;
  - `uniqueItems` on two 20 KB strings, reached the same way: 3.2 s (1 step per application, `n(n−1)/2` with `n = 2`);
  - `propertyNames` and `additionalProperties` over one 60 KB member name, the same way: 0.28 s and 0.17 s.

  An honest schema spending the whole budget validates in tens of milliseconds. Sol's finding 7 is a hole in 0004's portable regex weight: `(?:\p{L}{1000}){0,}` weighs 0, since its largest bound is 0, yet the engine compiles the operand once, as for `*`, and Rust's `regex` refuses it. Finding 8: an implementation's own nesting limit (Rust's default is 250 levels) would decide registration for patterns RE2 accepts. Implementing finding 6 showed one more difference: RE2 lets a repetition follow a flag directive and applies it to the operand before the directive, so `a*(?i)*` stacks two repetitions, which 0004 otherwise rejects.
- **Change:**
  - §6.4, the step costs. "Four keywords add more" becomes "These keywords add more", stating the rule that no step pays for much more than 64 bytes read. Each new cost is `max(1, ⌈s/64⌉)`, with `s` the UTF-8 length of the name or string read:
    - `uniqueItems: true` adds `⌈b/64⌉`, where `b` is the serialized length of the array;
    - `minLength` and `maxLength` on a string cost like `pattern`;
    - on an object, each name read: for `required`, each listed name; for `dependentRequired`, each member name of its value and each name those members list; for `properties` and `dependentSchemas`, each member name of their value, present in the instance or not; for `additionalProperties` and `propertyNames`, each member name of the instance;
    - `allOf`, `anyOf` and `oneOf` add one step per branch, on any instance.
  - §6.4, the regex subset:
    - `{0,}` weighs its operand once, like `*`, and an exact `{0}` still weighs 0;
    - groups nest at most 100 deep;
    - a repetition operator after a flag directive repeats the operand before the directive, as in RE2, and is rejected when that operand is already repeated (`a*(?i)*`).
  - The status line lists 0007.
- **Why:** each new charge prices work the bus must do, so total work stays proportional to steps, about 64 bytes per step. Charging names regardless of presence keeps the cost independent of the instance's shape and of evaluation order, as 0004 decided. Charging branches makes a constant branch cost something without changing what non-constant branches cost. Honest schemas barely notice: a topic with 20 properties and 5 required fields pays about 25 more steps per payload, against a budget of 100 000.

  Three alternatives were rejected:
  - Making every application cost one step, booleans included, would change every cost and still leave name lookups and `uniqueItems` unpriced.
  - Charging each keyword by the serialized size of its whole value would charge nested subschemas again at every level, so an item schema of a few KiB would cap arrays at a few hundred items.
  - Leaving the costs alone and optimizing the validator would not help another implementation, which the same budget must also bound.

  The validator also no longer builds an instance path or clones a member name unless a failure is reported. That is an implementation change, so it needs no spec text. One cost stays unpriced: cloning a schema location under a very long `$defs` or `properties` name. It measures about 1 µs per application for a 30 KB name, so at most about 0.2 s at the full budget.

  `{0,}` counts once because the engine compiles one copy, as for `*`. An exact `{0}` compiles none. 100 levels of groups leave room for any realistic pattern; translations add at most one level per group, so they stay below every engine default. The flag-directive rule keeps "stacked repetitions are rejected" true however the operators are spelled.
- **Review:** Sol (gpt-6.2-sol), round 2 on 2026-12-07: changes required (`docs/plans/m1-core-slice/reviews/02-sol.md`, "Round 2"). Not accepted yet.
