# rusby

A small scripting language for [Advent of Code](https://adventofcode.com). It reads like Ruby, brings the
helpers you want for puzzles, and runs on an interpreter written in Rust.

```ruby
class Day01 < Helper
  def self.part1
    file.lines.tally.sort_values { -_1 }.keys[0, 3].ints.mul
  end
end

test Day01.part1 == 108962172
```

```
$ rusby day01.rsb
ok    Day01.part1   0.001s
```

> Status: early prototype.

## Setup

For Debian on x86-64, also inside WSL.

```bash
git clone git@github.com:rolfschmidt/rusby.git
cd rusby
./setup.sh
```

The script asks before it installs missing Debian packages, builds rusby for the CPU of the machine and puts it
into `~/.local/bin`. To update later:

```bash
rusby update
```

## Usage

| Command | What it does |
| --- | --- |
| `rusby day01` | Run a script, the ending `.rsb` is optional |
| `rusby 2026` | Run all scripts of a folder, `rusby .` for the current one. `day00.rsb` is skipped |
| `rusby -e 'puts [1, 2].sum'` | Run code from the command line |
| `rusby doc flood_pos` | Explain a built-in function with an example and its return value |
| `rusby check *.rsb` | Only check the syntax |
| `rusby convert day01_spec.rb > day01.rsb` | Turn an RSpec solution into a rusby script |
| `rusby update` | Pull the latest version and rebuild |

Start a new day by copying [examples/day00.rsb](examples/day00.rsb).

## Tests

A test is one line: `test`, the call, `==` and the expected value. The first failing test stops the run.

```ruby
test Day09.part1 == 8126432078
test Day07.part1 == '13048,18671'
```

```
ok    Day09.part1   0.012s
FAIL  Day07.part1   0.003s
      expected: "13048,18671"
      got:      "13048,18670"
```

While working on a day, print the result and stop before the tests with `return`:

```ruby
puts Day09.part1
return

test Day09.part1 == 8126432078
```

## Puzzle input

| Function | Returns |
| --- | --- |
| `file` | Your puzzle input |
| `file_test` | The first example of the puzzle page |
| `test?` | `true` after `file_test` was used |
| `part2?` | `true` while `part2` is running |

Input is downloaded once and stored next to the script as `day01.txt` or `day01_test.txt`. For that, set
`AOC_SESSION` to your session cookie and keep the year in the path, for example `2026/day01.rsb`. The day comes
from the class name.

## Syntax

### Values and variables

```ruby
count = 42
name  = 'SHOVEL'
text  = "#{name}: #{count}"
list  = [1, 2, 3]
costs = { 'a' => 1, level: 2 }
range = (0..9)                     # 0...9 excludes the end
seen  = Set.new
hits  = Hash.new(0)                # default value

from, to = 'a -> b'.split(' -> ')  # multiple assignment
first, *rest = list
@rooms ||= {}                      # assign once, then remember
```

Integers grow as needed, like in Ruby. Only vector components are limited to 64 bits, an overflow there is an error.

### Conditions and loops

```ruby
puts 'big' if count > 10
value = count.even? ? 'even' : 'odd'

case text
when /^SHOVEL/ then puts 'found'
when 'a', 'b'  then puts 'letter'
else puts 'nothing'
end

while list.present?
  item = list.shift
  next if item == 2
  break if item > 5
end

while_stable do                    # repeats as long as `stable` is called
  stable if improve(map)
end
```

### Methods, blocks and lambdas

```ruby
def walk(map, pos, wrap: false)    # default values and keyword arguments
  pos + DIR_UP                     # the last expression is the result
end

[3, 1, 2].sort_by { |n| -n }
[3, 1, 2].map { _1 * 2 }           # _1 or it: the first block argument
%w[1 2].map(&:to_i)

free = ->(pos) { map[pos] == '.' }
free.call(pos)
```

### Classes

```ruby
class Dog < Animal
  attr_accessor :name

  def initialize(name)
    super
    @name = name
  end

  def to_s = "Dog #{name}"
end

State = Struct.new(:pos, :cost) do
  def better?(other)
    cost < other.cost
  end
end
```

### Extending classes

Every class is open, the built-in ones too.

```ruby
class String
  def shout
    upcase + '!'
  end
end

'hey'.shout  # => "HEY!"
```

`alias_method` keeps the original around, `include` adds the methods of a module. Put your own extensions into
`helper.rsb`. It is loaded automatically from the folder of the script or the one above. Other files are loaded
with `require './name'`.

### Regular expressions

rusby uses PCRE2, including lookarounds, `\K`, backreferences and named groups.

```ruby
'x1y22'.scan(/([a-z])(\d+)/)       # => [["x", "1"], ["y", "22"]]
'foobar'.gsub(/(?<=foo)bar/, '!')  # => "foo!"
'price: 10'.match(/(?<n>\d+)/)[:n] # => "10"
```

## Puzzle helpers

This is only a selection. All functions with examples and return values are in the [reference](docs/reference.md), or
in the terminal with `rusby doc NAME`.

### Reading input

```ruby
"a\nb".lines             # => ["a", "b"]
"a\n\nb".blocks          # => ["a", "b"]
'x=-3, y=4'.ints         # => [-3, 4]
'aoc 4abc'.words         # => ["aoc"]
"#.\n.#".to_map          # Map with vectors as keys
"#.\n.#".to_2d           # => [["#", "."], [".", "#"]]
```

### Vectors

```ruby
pos = Vector.new(1, 2)
pos + DIR_RIGHT          # => Vector(2, 2)
pos.manhattan(other)
pos.rotate_right
pos.x += 1               # vectors can be changed, use clone for a copy
```

Directions: `DIR_UP`, `DIR_RIGHT`, `DIR_DOWN`, `DIR_LEFT`, the lists `DIRS_PLUS`, `DIRS_DIAG` and `DIRS_ALL`, and
the lookups `DIRS_OPPOSITE` and `DIRS_STRING`.

### Maps

```ruby
map = file.to_map
map[Vector.new(0, 0)]
map.maxx                 # also minx, miny, maxy
map.select_value('#').keys
map.steps(pos)           # neighbours inside the map
map.flood_pos(pos)       # connected area with the same value
```

### Shortest paths

```ruby
steps, path = map.shortest_path(start, stop, block: '#')

skip_on = ->(map:, pos:, dir:, path:, seen:, data:) { map[pos] == '#' }
steps, path = map.shortest_path(start, stop, skip_on: skip_on)
```

`steps` counts the start position. With `stop_on` and `data: { cost: 0 }` you can search by cost.

### More

| Helper | What it does |
| --- | --- |
| `present?`, `blank?`, `presence`, `exclude?`, `second` | Known from Rails |
| `list.mul`, `list.ints`, `list.tally` | Product, numbers, counts |
| `Heap.new { \|a, b\| a[0] < b[0] }` | Priority queue with `<<` and `pop` |
| `cache(a, b) { ... }` | Remembers the result for these arguments |
| `Parallel.map(list) { ... }` | Runs the block on all cores, `in_processes: 4` limits it |
| `Graph.new(edges)` | `all_distances`, `shortest_path`, `count_paths`, `minimum_cut` |
| `[1..3, 2..5].add_ranges(8..9)` | Also `sub_ranges` and `intersect_ranges` |

### Z3

`Z3::Solver` and `Z3::Optimize` work like in the Ruby gem.

```ruby
solver = Z3::Solver.new
a = Z3.Int('a')
solver.assert(a >= 0)
solver.assert(94 * a + 22 == 210)
solver.model[a].to_i if solver.satisfiable?  # => 2
```

Also available: `Z3.Real`, `Z3.Bool`, `Z3.Or`, `Z3.And`, `Z3.Not`, `minimize` and `maximize`.

## Not supported yet

- Subclasses of `String`, `Array`, `Hash` and `Set`
- `BigDecimal` and `Rational`
- Gems

## Development

How it is built and which decisions were made: [AGENTS.md](AGENTS.md).
