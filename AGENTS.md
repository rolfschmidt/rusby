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
| Helper files | `helper.rsb` one level above the script is loaded first, then the one next to it. `require` prefers `.rb` over `.rsb` and never runs the tests of the other file |
| JIT | Own code generator for x86-64, no crate. It must never change a result |
| Dependencies | No crates |
| Build | `setup.sh` installs `llvm` and builds twice: the first version counts what the scripts in `tests` use, above all `tests/train.rsb`, the second one is built for that. No puzzle solutions and no puzzle input for the training. `FAST=1 ./setup.sh` or a plain `cargo build --release` for a quick look |
| Documentation | Every helper has an entry with example and return value in the reference of the README. `rusby doc NAME` searches it, a test checks the examples. Benchmark, contributing and license stay at the end of the README |
| Errors | Show the source line with a mark. A missing `end` names the open block, uncaught errors show the call chain, unknown names get a suggestion |
| License | MIT. Contributions are unlikely to be accepted, nothing that makes the language slower in general |
| Benchmark | The days in the repository `rusby-benchmark`, compared with the latest stable Ruby only. Ports keep the algorithm and nearly the same syntax, no optimizing inside a solution. Speed has to come from rusby itself. The README shows a table per year. Ruby does not change, so its times stay as they are until a new version comes (`ruby-*.csv` in that repository). Its `bench.sh` runs only rusby, takes the best of up to ten runs, prints the table and lists the parts in which Ruby is faster, update the table after every full run and report what changed per year |

## Layout

| File | Content |
| --- | --- |
| `src/lexer.rs`, `src/parser.rs`, `src/ast.rs` | Text to syntax tree. Local variables are resolved to slots while parsing |
| `src/interp.rs` | Evaluation, method lookup, calls, exceptions. `eval` holds only hot nodes, the rest is in `eval_more` |
| `src/builtins.rs` | Core methods, one function per type |
| `src/prelude.rsb` | Core methods written in rusby, taken from `helper.rb`. Holds the comments of `helper.rb`, functions written in Rust are described in one block at the end of their class |
| `src/value.rs` | Values, symbols, ordered hash |
| `src/regex.rs`, `src/z3.rs`, `src/parallel.rs`, `src/intloop.rs`, `src/bigint.rs`, `src/decimal.rs`, `src/json.rs`, `src/input.rs`, `src/convert.rs`, `src/alloc.rs` | PCRE2, Z3, forked workers, integer loops, big integers, BigDecimal, JSON, puzzle input, RSpec converter, small-object allocator |
| `src/errors.rs` | Error messages with source line, open block, call chain and suggestions |
| `src/jit.rs` | Machine code for blocks, methods and loops that run often |
| `src/list.rs`, `src/text.rs`, `src/find.rs` | Storage of a list and of a text (up to 23 bytes without memory of its own), text search with SIMD |
| `src/hot.rs` | Short way for frequent core methods |
| `src/doc.rs` | `rusby doc`, shows the reference of the README, which is compiled into the binary |
| `build.rs` | Turns every `s::name` in the sources into a symbol number. `_q` means `?`, `_x` means `!`, `op_add` means `+` |

It walks the syntax tree directly, with a few shortcuts that never change a result:

- `while` loops that only calculate with integer variables run as register code (`src/intloop.rs`).
- A `Heap` whose block looks like `f(a) < f(b)` calculates `f` once per entry.
- Copying and dropping a value changes the reference counter without looking at its kind (`count` in `src/value.rs`, checked at the start).
- String keys and vector keys are frozen, so they can be shared and strings remember their hash.
- `exec` runs statements whose value nobody needs.
- Frequent core methods with at most one argument have a short way in `src/hot.rs`. It only looks at receiver and argument, so no reference counts change. Everything else goes through `src/builtins.rs`.
- Expressions of integers, attributes and list entries are calculated in one go (`calc` in `src/interp.rs`). It has no side effects, so it can give up at any point.
- A hash or set whose keys are vectors or integers close to each other finds them by position (`Area` in `src/value.rs`), without hashing.
- A copied hash or set shares its content until one of the two changes (`OMap`).
- `map[y][x]` and `list[i] += n` work on the entry in place (`nested`, `op_entry`).
- Methods that only calculate (`Code::pure`), such as `manhattan` or `overlaps?`, are done by `calc` without a call. If something else than an
  integer turns up, the call runs the normal way. Other methods use their variables again (`vars`, `keep`).
- `each`, `times` and similar run their block without a result (`run_block`). The usual iterators over lists and ranges skip the general way (`each_fast`).
- A text remembers its hash until it changes, so every change has to call `touch`. A hash remembers its last hit (`last`) and tries the entry after it
  first while a script walks through the keys in the order in which they were added (`next`).
- Taking elements off the front of a list only moves its start (`src/list.rs`). A list whose slices are added up again and again remembers sums from the start
  (`slice_sum`), so every change of a list has to call `changed`. In machine code `l[a..b].sum` is then a subtraction (`num`).
- Operators have short ways too, until a script defines one for a built-in type (`redef`).
- `return x` and `next x` at the end of a body become plain values, guards like `next if a` become a branch (`tail` in the parser).
- A method without blocks reuses its call frame, arguments go straight into its variables.
- `number.to_s[-1]` and `number.to_s(2)[-16..]` make a text only of the digits that are asked for (`h_digit`).
- `hash[:name]` and `hash['name']` remember at every place in the script where the key was the last time (`h_key`).
- `x = x.sub(old, new)` changes a long text in place if nobody else has it (`h_sub`).
- Memory comes in pages of 2 MB as soon as a script needs more than a little (`src/alloc.rs`).
- `shortest_path` copies the path only for a `skip_on` that reads `path` or `seen`.

The JIT (`src/jit.rs`) translates code after 300 runs. Integers, conditions, local variables, list
entries, attributes, coordinates and jumps become machine code, every other node calls the interpreter. Blocks of the usual iterators become a part of the code around them (`block_loop`), calls of a known method skip the search (`direct_call`). Variables stay in their `Env`, so there is never a way back to take. A new node type needs no
change there. An iterator that is only started once is handed over in the middle, after 300 rounds (`Rest`, `iterate`). Methods that only calculate
become a part of the caller (`body`, `num`, `is`): they keep their variables on the stack and change nothing else, so as soon as something is not an
integer the real call starts from the beginning. Expressions and
conditions use the same way (`quick`): every value is checked and loaded once and stays in a register, the general code stands behind it. A loop looks up once where the
variables of blocks further out are (`outer`), and `list[i][j]` counts no reference for the list in between (`deep`). A known method is started without the
interpreter (`call_code`): its variables come from a list of used ones (`Method::env`), the frame of the last call is taken again. A place that has never run is translated without knowing anything about it. It counts, and after 100
runs the whole code is translated again (`never_ran`). `RUSBY_JIT=0` switches it off, `RUSBY_JIT=1` translates at the first run. `tests/all.sh` runs everything both ways.

Two things keep the processor from waiting, do not undo them:

- The kind of a `Value` takes 8 bytes (`repr(u64)`), so a value is written and read in the same whole words.
- The inner functions return a `Raw` in registers (`eval_raw`, `call_raw`, ...). The functions without `_raw` only wrap them.

Measure with `perf` before adding another one.

## Adding a feature

Everything works without the points below, but only with them a new feature is as fast as the rest:

- **Core method with at most one argument**: if it runs no script code, add it to `is_hot` and `hot0` or `hot1` (`src/hot.rs`). Return `None` for everything
  unusual, then the general way in `src/builtins.rs` does it. Only look at receiver and argument, do not clone them.
- **Iterator with a block**: add it to `each_fast` (`src/interp.rs`) and to `can_inline` and `iterate` (`src/jit.rs`), the same name in all three. Then its block
  becomes a part of the machine code and a long run is handed over in the middle.
- **New node in the syntax tree**: the JIT leaves it to the interpreter (`other`) on its own. If it is used inside of loops, give it an arm in `expr` or `stmt`
  that evaluates its parts as machine code and passes the finished values to a small `h_...` function. The parts are what costs time, not the call.
- **Something that is looked up by name** (method, attribute, class): use a `Site` and compare class and version. Never look it up again for every call.
- **Lists**: copy with `List::to_vec` or `copy`, never entry by entry. `all_plain`, `quick_sum` and `Value::position` work on several entries at once.
  Known length: `Vec::with_capacity`.
- **Texts**: compare with `Text::same` and `cmp`, add up with `text::add`, copy with `string` instead of `to_string`, search with `src/find.rs`. Call `touch` after every change. Use `Value::ascii` if the text is known to be plain ASCII.
- **Values**: pass `&Value` and hand over with `std::mem::take`, a clone costs a reference count twice. `discard` instead of dropping. Return `Raw` from inner
  functions that are not inlined.
- **No name as text in hot code**: `Id::str` looks into a table. Compare with `s::name`.
- **Training**: something that will be used a lot belongs into `tests/train.rsb`, otherwise the compiler takes it for rare and builds it for size.
- **Machine code**: registers do not survive a call. Values that wait belong into slots (`push`), otherwise an error in between loses them. A shortcut has to check
  kind and version and must be able to fall back to the call.

For every such change:

- Write cases that try to break the shortcut (other classes at the same place, a method that is defined again, integers that get too big, floats, `nil`, `break`,
  `next`, `redo` and errors inside of a block, a list that changes while it is walked through) and let Ruby print the expected output. They run with
  `RUSBY_JIT=0`, `1` and without it.
- Compare the old and the new binary in cycles, for a small loop and for some days. What is not faster goes out again.

## Speed notes

Where to go on. Keep this section up to date after every round: add what helped, remove what is solved. In the long run every
single part should be faster than in Ruby.

### State

December 2026: 10.0 times as fast as Ruby 4.0.10 over all years, 2.0 times as fast as Ruby with YJIT before the JIT was added
(not measured again since). `bench.sh` in `rusby-benchmark` prints the current numbers. All times come from a laptop (Ryzen AI Max+ PRO 395, WSL). Its clock
changes a lot, so compare two versions in cycles (`perf stat -e cycles:u`), not in seconds.

### Where Ruby is still faster

| What | rusby | Ruby | Ruby with YJIT | Seen in |
| --- | --- | --- | --- | --- |
| Call of a method with a block, `yield` | 42 ns | 46 ns | 21 ns | |
| Call with keyword arguments | 43 ns | 40 ns | 13 ns | 2024/22, `pos?` in 2023/14 |
| Call of a small method | 14 ns | 29 ns | 11-20 ns | 2022/15, 2022/19 |
| Recursion (`fib`) | 10 ns | 17 ns | 1 ns | |
| 2 parts below 1 ms | | | | 2015/08 part 2 and 2026/08 part 1, the first runs before the JIT starts |

Over a minute in Ruby: 2018/11 part 2, 2023/22 and 2023/23 part 2, `bench.sh` prints their times. They are not part of the factor.

### Where the time goes

Over all days (`tools/profile.sh`): machine code 9 %, dropping values 8 %, hash tables with hashing and comparing 8 %, calls out of
the machine code (`h_call`, `h_hot`, `h_bin`) 10 %. The rest is spread over many core functions, none of them above 4 %.
Measured before methods became a part of the machine code.

### What helped most

| Change | Effect |
| --- | --- |
| `Value` as two whole words, results in registers (`Raw`) | basic operations twice as fast, the processor had waited at every copy |
| JIT | days 1.2 to 2 times as fast, `while` loops 5 times |
| Small methods inside of the machine code | 2023/06 5.9 times, 2022/15 3.2 times as fast |
| Next entry of a hash first | 2015/06 2.4 times as fast, it had waited for the memory more than half of its time |
| Iterators get fast in the middle, blocks of `loop` and without parameters in the JIT | an empty round from 38 to 3 cycles, days up to 1.3 times as fast |
| Kind and content of the entries of a list added up together | sums of slices 1.6 times as fast |
| The kind of an object is known in the JIT from the start | 2023/22 part 1 from 38 s to 15 s, together with a short way for `==`. Attributes had taken the long way if the first machine code belonged to a class method |
| Copied hashes share their content | 2023/23 part 1 from 18 s to 0.4 s, together with counting `keys` without a list |
| Small methods calculated in place | 2022/15 from 24 s to 17 s |
| More iterators, blocks like `\|a, b\|`, hashes and sets as a part of the machine code | 2022/20 2.8 times, 2022/23 1.7 times as fast |
| Attributes, keywords, `part2?` and new objects without the interpreter | 2023/14 1.5 times, 2018/09 1.3 times, 2022/19 1.2 times as fast |
| Lists copied, searched, added up and dropped as a whole | sums 2 to 5 times as fast. The compiler does not find that way, so it is written with AVX2 (`wide` in `src/value.rs`) |
| Pieces of texts and `to_s(2)` without the general way | 2017/15 1.4 times as fast |
| Build with a profile (`setup.sh`) | nearly everything 1.2 to 1.5 times as fast |
| Sums of slices from sums from the start | 2018/11 part 2 from 33 s to 13 s |
| `x == 'text'` in machine code, `include?`, `ints` and `pos?` without a detour, texts sorted by whole words | 2023/14 1.8 times, 2022/16 1.4 times, 2018/14 1.3 times as fast |
| Search in texts with 32 instead of 16 bytes, what is ASCII stays ASCII after `sub` | 2024/09 1.3 times as fast |
| Places that ran for the first time after the translation get a second one | 2024/07 1.1 times as fast, everything where part 2 uses other branches than part 1 |
| Expressions with integers in registers (`quick`), vectors added without a detour | 2022/23 1.3 times, 2022/15 and 2019/16 1.1 times as fast |
| Texts put together without a `String` in between, long ones compared at a few places first | 2015/10 1.9 times, 2017/06 1.7 times as fast |
| `case` with every kind of pattern in machine code, `Math.sqrt` and MD5 without looking for the class by name | 2025/08 1.4 times, 2017/16 1.1 times as fast |
| `text.chars[i]` without the list of all characters | 2018/02 6.7 times as fast |
| Integer keys of a hash by position, attributes that hold objects and variables of a class in machine code | 2017/25 and 2018/09 1.3 times as fast |
| `join` without a copy of the list, `text.chars.ints` without a text for every digit, short texts searched without preparation, `x.name \|\|= v` in machine code | 2015/11 1.7 times, 2018/14 1.4 times, 2019/13 1.3 times as fast |
| Variables of blocks far outside looked up once per loop, `list[i][j]` without a reference for the list in between | 2015/15 1.4 times, 2022/14 1.3 times, 2023/14 1.2 times as fast |
| `each_slice(3) { \|a, b, c\| ... }` without a list for every piece (`run_row`) | 2019/13 1.5 times as fast |
| `x = x.sub(old, new)` in place | 2024/09 1.1 times as fast |
| Pages of 2 MB instead of 4 KB for scripts that use much memory | 2024/22 1.2 times, 2015/20 1.17 times, 2022/16 1.08 times as fast |
| `BigInt::parse` with 72 digits in one go, `to_i` of short numbers byte by byte | 2019/11 1.2 times as fast |
| Sums of slices as a subtraction in machine code | 2018/11 3.5 times as fast, about 6.7 s less |
| Digits of a number without the whole text, fixed keys of a hash remembered per place, `sort_by`, `min_by`, `max_by`, `group_by` and `uniq` keep the variables of their block (`item`) | 2017/15 1.9 times as fast, small loops 1.7 to 4 times |
| Methods started straight from machine code | 2024/07 and 2022/24 1.1 times as fast |
| Reference counters and `==` of objects in machine code | 1.3 times as fast in a loop that compares objects |
| Search in texts with SIMD | 2024/09 from 11 s to 3 s |
| `BigInt::parse` with 18 digits at once | 2019/11 from 30 s to 3 s |
| Blocks of iterators inside of the machine code | a round of `each` from 11 ns to 2 ns, days only about 5 % because the time is spent elsewhere |
| Index by position for vector keys, last hit in a hash | maps and sets of positions, repeated keys |
| `delete_at` and `shift` move the shorter side | 2018/05 from 4.6 s to 1.2 s |

### What did not help

- Estimates that were too small for a round of their own: `dup` of a short list takes 54 cycles and all short core methods (`h_hot`) together 9 s over all
  days. Without the four longest days machine code takes 17 s, checks of kinds 3.4 s and reference counters 3.8 s of that.
- Remembering the hash of a list: all hashing together takes 2.8 s. The rest of the 29 s around hashes has many different causes, mostly waiting for the memory.
- `(0..n).to_a.reverse.any?` without building the lists: 2023/22 from 7.9 s to 6.6 s at best, measured with a changed copy of the script.
- Kinds that the JIT remembers instead of checking them again: measured with a version that leaves out every check of a kind that always goes the same way in
  that very run, so nothing real can be better. 4.8 % fewer cycles over 68 days, 2.2 % for the days of the factor. 2023/22, 2022/15 and 2018/11 1.2 times as fast,
  most days nothing. Keeping integers in registers across statements was not part of it.
- `realloc` of the system for blocks below 32 KB: slower than a new block from the free lists, 2023/20 lost 15 %.
- `-align-loops` for the compiler: not more than the usual differences between two builds. Builds with a profile differ by up to 15 % on single days with
  the same number of instructions.
- Growing big blocks with `mremap`: it splits the huge pages, copying them is faster.
- Time in the kernel: 11 s over all days, more than half of it in 2025/12, which runs in parallel.
- Asking for the entries of a list a few rounds ahead (`prefetcht0`): 2022/20 1.1 times as fast, but 2022/15 16 % and others 3 to 8 % slower.
- MD5 with all rounds written out: only a few percent, every step waits for the one before.
- Short texts without memory of their own brought little by themselves, because small blocks of memory are cheap here (`src/alloc.rs`). They pay off
  through fast comparing.

### Ideas

Over all days the time is spread widely now: machine code 23 %, `[]` of a hash 6 %, `src/hot.rs` 7 %, giving memory back 5 %, everything else below 4 %. 50 of
the 342 parts take 80 % of the time. Several of them mostly wait for the memory (2022/20, 2015/20, 2015/06).

- Methods with a block as a part of the caller, and calls with a block without a new `ProcT`.
- Iterators such as `each_slice`, `each_cons`, `sort_by` and `map.with_index` as a part of the code.
- `hash[:name] = v` could remember the position like `hash[:name]` does.

### How to measure

- `bench.sh`, `tools/profile.sh`, `tools/compare.sh` and `tools/micro.sh` in `rusby-benchmark`, described in its README. Do not use
  `perf -g`, it does not work here.
- Single instructions that take very long are mostly a load that waits for a store of another size.
- For a single change compare two binaries directly, both built in the same way. A whole run is only good enough for the overall factor.
- An answer that only comes from a profile is a guess. Measure before and after every change.

## Known differences from Ruby

Found while comparing, none of them matters for a solution so far:

- A method at the top level such as `def div(a, b)` hides the core method `Integer#div`.
- `1 == object` and `list.include?(1)` never ask an own `==` of the object, only the left side is asked.
- `"\0".inspect` shows `"\0"` instead of `"\u0000"`.
- `case x when 1 then ...` has to be written over several lines.
- A change of a frozen object raises a `RuntimeError`, there is no `FrozenError`.
- `Comparable === 3` and `Enumerable === []` are false.
- `"#{5}"` and `[5].join` do not ask an own `Integer#to_s`.
- Endless recursion raises a `StandardError`, there is no `SystemStackError`.
- `String#sum` and `ascii_only?` are missing.
- `freeze` of a list has no effect.
- `'1__0'.to_i` is 10 and `'_1'.to_i` is 1, Ruby stops at such an underscore.
- Sorting integers never asks an own `Integer#<=>`.
- Core methods ignore arguments that are too many, `'x'.to_s(2)` raises no error.
- `2 & 0.5` calculates instead of raising a `TypeError`.
- Entries of a `Heap` that are equal come out in another order than from `rb_heap`.
- `rusby doc NAME | head` ends with a panic (broken pipe).

## Checks

```bash
./setup.sh
tests/all.sh
```

Run it before every push. `tests/core.txt`, `loops.txt`, `bigint.txt`, `lists.txt`, `search.txt`, `copies.txt`, `calls.txt`, `jit.txt`, `iterators.txt`, `objects.txt`, `texts.txt`, `hot.txt`, `cold.txt`, `numbers.txt`, `cases.txt`, `keys.txt`, `joins.txt`, `nested.txt`, `direct.txt`, `digits.txt`, `slices.txt`, `windows.txt`, `places.txt` and `maps.txt` are the output of Ruby with `helper.rb`, so these
scripts have to stay valid Ruby. `tests/errors.sh update` writes the expected error messages again.

A new core method belongs into the function of its type in `src/builtins.rs`, with a line in `tests/core.rsb`
and an entry in the reference of the README, also in the table above it. Write `# => ?` as the result and let rusby fill it in:

```bash
FILL=1 rusby tests/reference.rsb > /tmp/README.md && cp /tmp/README.md README.md
```
