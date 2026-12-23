# Notes for contributors and agents

rusby is a Ruby-like scripting language for Advent of Code, interpreted by Rust. The goal is to solve
Advent of Code 2027 with it. The syntax follows the solutions in `rolfschmidt/advent-of-code`.

## Decisions

Keep this list up to date. Add new decisions here, do not leave them in a chat.

| Topic | Decision |
| --- | --- |
| Name, extension | `rusby`, `.rsb` |
| Language | All output, errors, code, comments and docs are in English |
| Platform | Only Debian on x86-64, also in WSL. Built per machine with `target-cpu=native` |
| Syntax | A subset of Ruby. Existing solutions should run unchanged apart from their tests |
| Tests | `test call == expected`, one line. No RSpec, no `describe`, `it` or `expect` |
| Open classes | Every class can be reopened, `alias_method`, `super` and `include` work, core methods can be replaced |
| Core or helper | Rust: used by many solutions or expensive. Script: everything else, so it stays easy to change |
| Helper behaviour | Where `helper.rb` changed Ruby (`lines`, `count`, descending ranges), its behaviour is the default |
| Vectors | Mutable with reference semantics, like in Ruby. Hash, Set and Map keep their own copy of a vector key. Constants such as `DIR_UP` are locked |
| Regex | PCRE2, loaded from the system library at runtime. `^`/`$` match at line breaks and `/m` lets `.` match newlines, as in Ruby |
| Z3 | Follows the Ruby gem `z3`. The system library `libz3.so.4` is loaded on first use, everything else works without it |
| Parallel | Forked processes, like the Ruby gem, because values are not thread safe. Changes to outer variables stay in the worker. `in_threads` runs one after the other |
| Input | `file` and `file_test` download with `AOC_SESSION` and cache next to the script. The token goes to curl through stdin |
| Integers | Plain `i64`, a result that does not fit becomes a `BigInt` (`src/bigint.rs`) and goes back as soon as it fits. Vector components stay at 64 bits, an overflow raises an error |
| Dependencies | No crates |
| Documentation | Every helper has an entry with example and return value in the reference of the README. `rusby doc NAME` searches it, a test checks the examples |
| Errors | Show the source line with a mark. A missing `end` names the open block, uncaught errors show the call chain, unknown names get a suggestion |
| Benchmark | The 2026 days, compared with Ruby, in their own repository `advent-of-prompt`. Ports keep the algorithm and nearly the same syntax, no optimizing inside a solution. Speed has to come from rusby itself |

## Layout

| File | Content |
| --- | --- |
| `src/lexer.rs`, `src/parser.rs`, `src/ast.rs` | Text to syntax tree. Local variables are resolved to slots while parsing |
| `src/interp.rs` | Evaluation, method lookup, calls, exceptions. `eval` holds only hot nodes, the rest is in `eval_more` |
| `src/builtins.rs` | Core methods, one function per type |
| `src/prelude.rsb` | Core methods written in rusby, taken from `helper.rb` |
| `src/value.rs` | Values, symbols, ordered hash |
| `src/regex.rs`, `src/z3.rs`, `src/parallel.rs`, `src/intloop.rs`, `src/bigint.rs`, `src/input.rs`, `src/convert.rs`, `src/alloc.rs` | PCRE2, Z3, forked workers, integer loops, big integers, puzzle input, RSpec converter, small-object allocator |
| `src/errors.rs` | Error messages with source line, open block, call chain and suggestions |
| `src/doc.rs` | `rusby doc`, shows the reference of the README, which is compiled into the binary |
| `build.rs` | Turns every `s::name` in the sources into a symbol number. `_q` means `?`, `_x` means `!`, `op_add` means `+` |

It walks the syntax tree directly, with a few shortcuts that never change a result:

- `while` loops that only calculate with integer variables run as register code (`src/intloop.rs`).
- A `Heap` whose block looks like `f(a) < f(b)` calculates `f` once per entry.
- String keys and vector keys are frozen, so they can be shared and strings remember their hash.
- `exec` runs statements whose value nobody needs.

Measure with `perf` before adding another one.

## Checks

```bash
cargo build --release
target/release/rusby tests/rusby.rsb     # every line has to be ok
target/release/rusby tests/reference.rsb # all examples of the reference have to be right
target/release/rusby tests/parallel.rsb  # every line has to be ok
tests/errors.sh                          # error messages have to look like tests/errors.txt
target/release/rusby tests/z3.rsb        # every line has to be ok, needs libz3-4
target/release/rusby tests/core.rsb      # output has to match Ruby with helper.rb
target/release/rusby tests/loops.rsb     # output has to match Ruby with helper.rb
target/release/rusby tests/bigint.rsb    # output has to match Ruby
```

A new core method belongs into the function of its type in `src/builtins.rs`, with a line in `tests/core.rsb`
and an entry in the reference of the README, also in the table above it. Write `# => ?` as the result and let rusby fill it in:

```bash
FILL=1 rusby tests/reference.rsb > /tmp/README.md && cp /tmp/README.md README.md
```
