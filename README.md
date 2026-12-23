# rusby

A small and fast scripting language for [Advent of Code](https://adventofcode.com). It uses the syntax of Ruby, comes with
many built-in functions for puzzles, such as maps, vectors, path finding and graphs, and runs on an interpreter written
in Rust.

```ruby
class Day01 < Helper
  def self.part1
    file.lines.tally.sort_values { -_1 }.keys[0, 3].ints.mul
  end
end

test Day01.part1 == 108962172
```

```
$ rusby day01
ok    Day01.part1   0.001s
```

## Setup

For Debian on x86-64, also inside WSL.

```bash
git clone git@github.com:rolfschmidt/rusby.git
cd rusby
./setup.sh
```

The script asks before it installs missing Debian packages, builds rusby for the CPU of the machine and puts it
into `~/.local/bin`. It builds twice, the second time for what the first version used most.
That makes rusby about a quarter faster and takes about two minutes, `FAST=1 ./setup.sh` leaves it out. To update later:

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

[examples/day00.rsb](examples/day00.rsb) is a template for a new day.

Puzzle input is downloaded once and stored next to the script. This needs the session cookie of
adventofcode.com in `AOC_SESSION` and the year in the path, for example `2026/day01.rsb`. The day comes from the class
name.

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

`return` ends a script early, which is handy to only print a result while working on a day:

```ruby
puts Day09.part1
return

test Day09.part1 == 8126432078
```

## Custom helpers

Every class is open, the built-in ones too. Shared methods belong into `helper.rsb`, which is loaded
automatically from the folder above the script and from its own folder.

```ruby
class String
  def shout
    upcase + '!'
  end
end

'hey'.shout  # => "HEY!"
```

## Reference

Every entry shows an example and its return value, a test checks them all. In the terminal, `rusby doc shortest` shows
the entries whose name contains "shortest".

Longer descriptions with examples are next to the code in [prelude.rsb](src/prelude.rsb).

| Topic | Functions |
| --- | --- |
| [Input](#input) | [file](#file), [file_test](#file_test), [test?](#test), [part2?](#part2) |
| [Text](#text) | [lines](#stringlines), [blocks](#stringblocks), [ints](#stringints), [words](#stringwords), [tokens](#stringtokens), [to_2d](#stringto_2d), [to_map](#stringto_map), [to_vec](#stringto_vec), [dash_pair](#stringdash_pair), [halve](#stringhalve), [count](#stringcount), [rsub](#stringrsub), [sequences](#stringsequences), [shortest_sequence_size](#stringshortest_sequence_size), [is_number?](#stringis_number), [is_upper?, is_lower?](#stringis_upper-stringis_lower), [present?, blank?, presence](#present-blank-presence) |
| [Lists](#lists) | [ints](#arrayints), [mul](#arraymul), [exclude?](#arrayexclude), [second](#arraysecond), [same?](#arraysame), [keys](#arraykeys), [to_h with a default](#arrayto_h-with-a-default), [highest_number](#arrayhighest_number), [to_lines, to_blocks](#arrayto_lines-arrayto_blocks), [deep_dup](#arraydeep_dup) |
| [Grids as nested lists](#grids-as-nested-lists) | [to_map](#arrayto_map), [pos, pos?](#arraypos-arraypos), [maxx, maxy](#arraymaxx-arraymaxy), [select_vec](#arrayselect_vec), [to_2ds](#arrayto_2ds), [rotated_variants, flipped_variants, all_variants](#arrayrotated_variants-arrayflipped_variants-arrayall_variants) |
| [Ranges](#ranges) | [add_ranges](#arrayadd_ranges), [sub_ranges](#arraysub_ranges), [intersect_ranges](#arrayintersect_ranges), [include_ranges?](#arrayinclude_ranges), [uniq_ranges](#arrayuniq_ranges), [ensure_ranges](#arrayensure_ranges), [intersection](#rangeintersection), [to_range](#to_range) |
| [Vectors](#vectors) | [Vector.new](#vectornew), [+](#vector), [manhattan](#vectormanhattan), [euclidean](#vectoreuclidean), [left, right, up, down](#vectorleft-vectorright-vectorup-vectordown), [rotate_right, rotate_left](#vectorrotate_right-vectorrotate_left), [diagonal_pos, diagonal_neg](#vectordiagonal_pos-vectordiagonal_neg), [middle](#vectormiddle), [magnitude](#vectormagnitude), [dot, cross](#vectordot-vectorcross), [angle_with](#vectorangle_with), [to_a](#vectorto_a), [to_vec](#to_vec), [can_see?](#vectorcan_see), [Vector.visibility_count](#vectorvisibility_count), [Vector3.new](#vector3new), [dirs](#arraydirs) |
| [Directions](#directions) | [DIR_UP](#dir_up), [DIRS_PLUS, DIRS_DIAG, DIRS_ALL](#dirs_plus-dirs_diag-dirs_all), [DIRS_OPPOSITE](#dirs_opposite), [DIRS_STRING, DIRS_ALPHA](#dirs_string-dirs_alpha) |
| [Maps](#maps) | [maxx, maxy](#mapmaxx-mapmaxy), [start, stop](#mapstart-mapstop), [select_value, reject_value](#mapselect_value-mapreject_value), [steps](#mapsteps), [to_2ds](#mapto_2ds), [each_2d](#mapeach_2d), [Hash.init_map](#hashinit_map), [flood_pos](#mapflood_pos), [flood_areas](#mapflood_areas), [area_edges, area_sides](#maparea_edges-maparea_sides), [shortest_path](#mapshortest_path), [shortest_path with costs](#mapshortest_path-with-costs), [find_paths](#mapfind_paths), [manhattan_paths](#mapmanhattan_paths), [select_pattern](#mapselect_pattern), [push_dir](#mappush_dir), [squares](#mapsquares) |
| [Hashes](#hashes) | [sort_values](#hashsort_values), [map_values](#hashmap_values), [reverse](#hashreverse), [+](#hash) |
| [Geometry](#geometry) | [poligon_area](#arraypoligon_area), [poligon_sides](#arraypoligon_sides), [rectangle_area](#arrayrectangle_area), [Box.new](#boxnew) |
| [Graphs](#graphs) | [Graph.new](#graphnew), [shortest_path](#graphshortest_path), [all_distances](#graphall_distances), [find_paths](#graphfind_paths), [count_paths, count_paths_with](#graphcount_paths-graphcount_paths_with), [minimum_cut](#graphminimum_cut) |
| [Tools](#tools) | [Heap.new](#heapnew), [cache](#cache), [while_stable](#while_stable), [Parallel.map](#parallelmap), [Node.new](#nodenew), [Z3::Solver.new](#z3solvernew), [Digest::MD5.hexdigest](#digestmd5hexdigest), [all_chars](#all_chars) |
| [Known from Ruby](#known-from-ruby) | All Ruby and Rails methods that work, by type |

### Input

#### `file`

The puzzle input as text. Downloaded once, then read from `day01.txt` next to the script.

```ruby
file.lines
```

#### `file_test`

The first example of the puzzle page, stored as `day01_test.txt`.

```ruby
file_test.lines
```

#### `test?`

True after `file_test` was used, for rules that differ in the example.

```ruby
limit = test? ? 10 : 1000
```

#### `part2?`

True while `part2` is running, also in methods it calls.

```ruby
rounds = part2? ? 1_000_000 : 100
```

### Text

#### `String#lines`

```ruby
"a\nb".lines  # => ["a", "b"]
```

#### `String#blocks`

Splits at empty lines.

```ruby
"a\nb\n\nc".blocks  # => ["a\nb", "c"]
```

#### `String#ints`

All integers in the text.

```ruby
'x=-3, y=4'.ints  # => [-3, 4]
```

#### `String#words`

Words that only have letters.

```ruby
'aoc 4abc cool'.words  # => ["aoc", "cool"]
```

#### `String#tokens`

Words that may have digits.

```ruby
'aoc 4abc cool'.tokens  # => ["aoc", "4abc", "cool"]
```

#### `String#to_2d`

```ruby
"#.\n.#".to_2d  # => [["#", "."], [".", "#"]]
```

#### `String#to_map`

Map with vectors as keys.

```ruby
"#.\n.#".to_map  # => {Vector(0, 0) => "#", Vector(1, 0) => ".", Vector(0, 1) => ".", Vector(1, 1) => "#"}
```

#### `String#to_vec`

Reads the text form of a vector.

```ruby
'3_4'.to_vec  # => Vector(3, 4)
```

#### `String#dash_pair`

```ruby
'3-7'.dash_pair  # => [3, 7]
'A-B'.dash_pair  # => ["A", "B"]
```

#### `String#halve`

```ruby
'abcd'.halve  # => ["ab", "cd"]
```

#### `String#count`

Counts single characters, longer texts also overlapping.

```ruby
'hello'.count('l')     # => 2
'aabaab'.count('aab')  # => 2
```

#### `String#rsub`

Replaces the last match.

```ruby
'abc123abc'.rsub('abc', 'X')  # => "abc123X"
```

#### `String#sequences`

Numbers that build the text when repeated. `count: 1` stops after the first one.

```ruby
'101010'.sequences            # => [101010]
'11111111'.sequences(count: 1)  # => [11111111]
```

#### `String#shortest_sequence_size`

Size of the shortest part that builds the text when repeated. `?` fits to everything.

```ruby
'abcabcab'.shortest_sequence_size  # => 3
'ab?bab'.shortest_sequence_size    # => 2
```

#### `String#is_number?`

```ruby
'-12'.is_number?  # => true
'1a'.is_number?   # => false
```

#### `String#is_upper?`, `String#is_lower?`

```ruby
'ABC'.is_upper?  # => true
'aBC'.is_lower?  # => false
```

#### `present?`, `blank?`, `presence`

For every value. Empty lists, empty text, text with only spaces, `false` and `nil` are blank.

```ruby
[].blank?       # => true
' '.present?    # => false
0.present?      # => true
''.presence     # => nil
```

### Lists

#### `Array#ints`

```ruby
%w[1 2].ints  # => [1, 2]
```

#### `Array#mul`

Product of all elements.

```ruby
[3, 5].mul  # => 15
```

#### `Array#exclude?`

```ruby
[1, 2].exclude?(3)  # => true
```

#### `Array#second`

```ruby
[1, 2, 3].second  # => 2
```

#### `Array#same?`

Checks if all elements are equal.

```ruby
[1, 1, 1].same?  # => true
```

#### `Array#keys`

All indexes.

```ruby
%w[a b].keys  # => [0, 1]
```

#### `Array#to_h` with a default

```ruby
%w[a b].to_h(0)  # => {"a" => 0, "b" => 0}
```

#### `Array#highest_number`

Highest number of this size, the order stays.

```ruby
[2, 9, 1, 8, 3].highest_number(3)  # => [9, 8, 3]
```

#### `Array#to_lines`, `Array#to_blocks`

```ruby
[1, 2].to_lines   # => "1\n2"
[1, 2].to_blocks  # => "1\n\n2"
```

#### `Array#deep_dup`

Copy including all nested lists and vectors.

```ruby
list = [[1], [2]]
copy = list.deep_dup
copy[0] << 9
list  # => [[1], [2]]
```

### Grids as nested lists

#### `Array#to_map`

```ruby
[%w[a b]].to_map  # => {Vector(0, 0) => "a", Vector(1, 0) => "b"}
```

#### `Array#pos`, `Array#pos?`

Value at a position, and the check if it is inside.

```ruby
grid = "ab\ncd".to_2d
grid.pos(1, 0)         # => "b"
grid.pos(5, 0)         # => nil
grid.pos?(x: 5, y: 0)  # => false
```

#### `Array#maxx`, `Array#maxy`

Also `minx` and `miny`, which are always 0.

```ruby
"abc\ndef".to_2d.maxx  # => 2
"abc\ndef".to_2d.maxy  # => 1
```

#### `Array#select_vec`

Positions of a value.

```ruby
"#.\n.#".to_2d.select_vec('#')  # => [Vector(0, 0), Vector(1, 1)]
```

#### `Array#to_2ds`

Back to text.

```ruby
"ab\ncd".to_2d.to_2ds  # => "ab\ncd\n"
```

#### `Array#rotated_variants`, `Array#flipped_variants`, `Array#all_variants`

Different versions of a shape after turning and mirroring.

```ruby
shape = "ab\ncd".to_2d
shape.rotated_variants.map(&:to_2ds)  # => ["ab\ncd\n", "ca\ndb\n", "dc\nba\n", "bd\nac\n"]
shape.flipped_variants.map(&:to_2ds)  # => ["cd\nab\n", "ac\nbd\n", "ba\ndc\n", "db\nca\n"]
shape.all_variants.size               # => 8
```

### Ranges

#### `Array#add_ranges`

Adds numbers or ranges and merges everything that touches.

```ruby
[1..3, 8..9].add_ranges(4..5)  # => [1..5, 8..9]
[5].add_ranges([6, 7])         # => [5..7]
```

#### `Array#sub_ranges`

```ruby
[1..10].sub_ranges(3..4)  # => [1..2, 5..10]
```

#### `Array#intersect_ranges`

```ruby
[5..7, 9..11].intersect_ranges(6..9)  # => [6..7, 9..9]
```

#### `Array#include_ranges?`

```ruby
[3..5, 6..8].include_ranges?(4..5)  # => true
[3..5, 6..8].include_ranges?(9)     # => false
```

#### `Array#uniq_ranges`

Merges overlapping ranges.

```ruby
[5..7, 6..11].uniq_ranges  # => [5..11]
```

#### `Array#ensure_ranges`

```ruby
[5, 6..7].ensure_ranges  # => [5..5, 6..7]
```

#### `Range#intersection`

Also written as `&`. Returns `nil` without an overlap.

```ruby
(1..5) & (3..9)  # => 3..5
(1..2) & (5..6)  # => nil
```

#### `to_range`

```ruby
4.to_range       # => 4..4
[2, 5].to_range  # => 2..5
```

### Vectors

#### `Vector.new`

Vectors can be changed. Use `clone` for a copy. A vector that is a hash key or a constant is locked.

```ruby
pos = Vector.new(1, 2)
pos.x += 4
pos       # => Vector(5, 2)
pos.to_s  # => "5_2"
```

#### `Vector#+`

Also `-`, `*` and `/`. The other side may be a list or a number.

```ruby
Vector.new(1, 2) + DIR_RIGHT  # => Vector(2, 2)
Vector.new(1, 2) + [3, 3]     # => Vector(4, 5)
Vector.new(1, 2) * 3          # => Vector(3, 6)
```

#### `Vector#manhattan`

```ruby
Vector.new(0, 0).manhattan(Vector.new(3, -4))  # => 7
```

#### `Vector#euclidean`

Straight distance.

```ruby
Vector.new(0, 0).euclidean(Vector.new(3, 4))  # => 5.0
```

#### `Vector#left`, `Vector#right`, `Vector#up`, `Vector#down`

```ruby
Vector.new(1, 1).up    # => Vector(1, 0)
Vector.new(1, 1).left  # => Vector(0, 1)
```

#### `Vector#rotate_right`, `Vector#rotate_left`

```ruby
DIR_UP.rotate_right  # => Vector(1, 0)
DIR_UP.rotate_left   # => Vector(-1, 0)
```

#### `Vector#diagonal_pos`, `Vector#diagonal_neg`

Mirrors a direction at `\` or at `/`.

```ruby
DIR_RIGHT.diagonal_pos  # => Vector(0, 1)
DIR_RIGHT.diagonal_neg  # => Vector(0, -1)
```

#### `Vector#middle`

```ruby
Vector.new(0, 0).middle(Vector.new(3, 4))  # => Vector(1.5, 2.0)
```

#### `Vector#magnitude`

Length, also called `r` and `norm`. `magnitude_sq` is the square of it.

```ruby
Vector.new(3, 4).magnitude     # => 5.0
Vector.new(3, 4).magnitude_sq  # => 25
```

#### `Vector#dot`, `Vector#cross`

```ruby
Vector.new(1, 2).dot(Vector.new(3, 4))    # => 11
Vector.new(1, 2).cross(Vector.new(3, 4))  # => 2
```

#### `Vector#angle_with`

Angle to another position, clockwise and starting at the top.

```ruby
Vector.new(0, 0).angle_with(Vector.new(1, 0)).round(3)  # => 1.571
```

#### `Vector#to_a`

```ruby
Vector.new(1, 2).to_a  # => [1, 2]
```

#### `to_vec`

```ruby
[1, 2].to_vec  # => Vector(1, 2)
4.to_vec       # => Vector(4, 4)
```

#### `Vector#can_see?`

Checks if no other position of the list is in between.

```ruby
all = [Vector.new(0, 0), Vector.new(1, 0), Vector.new(2, 0)]
all[0].can_see?(all[2], all)  # => false
all[0].can_see?(all[1], all)  # => true
```

#### `Vector.visibility_count`

How many others can be seen from each position. `Vector.visibility_list` has the details.

```ruby
all = [Vector.new(0, 0), Vector.new(1, 0), Vector.new(2, 0)]
Vector.visibility_count(all)  # => {Vector(0, 0) => 1, Vector(1, 0) => 2, Vector(2, 0) => 1}
```

#### `Vector3.new`

Three dimensions, with `+`, `-`, `*`, `/`, `euclidean`, `magnitude`, `normalize` and `product`.

```ruby
a = Vector3.new(1, 2, 2)
(a + Vector3.new(1, 1, 1)).to_a  # => [2, 3, 3]
a.magnitude                      # => 3.0
a.product(a)                     # => 9
```

#### `Array#dirs`

Steps between the positions of a path.

```ruby
%w[0_0 1_0 1_1].dirs  # => [Vector(1, 0), Vector(0, 1)]
```

### Directions

#### `DIR_UP`

Also `DIR_RIGHT`, `DIR_DOWN`, `DIR_LEFT`, `DIR_RIGHT_DOWN`, `DIR_LEFT_UP`, `DIR_LEFT_DOWN`, `DIR_RIGHT_UP` and
`DIR_CURRENT`. In a `Helper` class `top`, `right`, `bottom` and `left` are short forms.

```ruby
DIR_UP  # => Vector(0, -1)
```

#### `DIRS_PLUS`, `DIRS_DIAG`, `DIRS_ALL`

```ruby
DIRS_PLUS      # => [Vector(0, -1), Vector(1, 0), Vector(0, 1), Vector(-1, 0)]
DIRS_DIAG      # => [Vector(1, 1), Vector(-1, -1), Vector(-1, 1), Vector(1, -1)]
DIRS_ALL.size  # => 8
```

#### `DIRS_OPPOSITE`

```ruby
DIRS_OPPOSITE[DIR_UP]  # => Vector(0, 1)
```

#### `DIRS_STRING`, `DIRS_ALPHA`

`DIRS_STRING_OPPOSITE` turns a direction back into its character.

```ruby
DIRS_STRING['>']                # => Vector(1, 0)
DIRS_ALPHA['L']                 # => Vector(-1, 0)
DIRS_STRING_OPPOSITE[DIR_DOWN]  # => "v"
```

### Maps

#### `Map#maxx`, `Map#maxy`

Also `minx` and `miny`.

```ruby
map = "abc\ndef".to_map
map.maxx  # => 2
map.maxy  # => 1
```

#### `Map#start`, `Map#stop`

First and last position.

```ruby
map = "abc\ndef".to_map
map.start  # => Vector(0, 0)
map.stop   # => Vector(2, 1)
```

#### `Map#select_value`, `Map#reject_value`

Fields with or without a value. They also take a block.

```ruby
map = "#.\n.S".to_map
map.select_value('S').keys              # => [Vector(1, 1)]
map.reject_value('.').keys              # => [Vector(0, 0), Vector(1, 1)]
map.select_value { |v| v != '.' }.size  # => 2
```

#### `Map#steps`

Neighbours inside the map.

```ruby
map = "ab\ncd".to_map
map.steps(Vector.new(0, 0))                          # => [Vector(1, 0), Vector(0, 1)]
map.steps(Vector.new(0, 0), DIRS_ALL).size           # => 3
map.steps(Vector.new(0, 0), DIR_RIGHT, with_dir: true)  # => [[Vector(1, 0), Vector(1, 0)]]
```

#### `Map#to_2ds`

Text form for printing. `highlight` colours positions, `fill_nil: true` fills gaps with dots.

```ruby
"ab\ncd".to_map.to_2ds  # => "ab\ncd\n"
```

#### `Map#each_2d`

Calls the block with x, y and the vector.

```ruby
list = []
"ab\ncd".to_map.each_2d { |x, y, pos| list << [x, y] }
list  # => [[0, 0], [1, 0], [0, 1], [1, 1]]
```

#### `Hash.init_map`

```ruby
Hash.init_map(1, 0)     # => {Vector(0, 0) => ".", Vector(1, 0) => "."}
Hash.init_map(9).size   # => 100
```

#### `Map#flood_pos`

All connected positions with the same value. `values:` allows more than one.

```ruby
map = "aab\nbab".to_map
map.flood_pos(Vector.new(0, 0))  # => Set[Vector(0, 0), Vector(1, 0), Vector(1, 1)]
```

#### `Map#flood_areas`

All connected areas.

```ruby
"aab\nbab".to_map.flood_areas.map(&:size)  # => [3, 2, 1]
```

#### `Map#area_edges`, `Map#area_sides`

Outer edges of an area as pairs of position and direction, and the same with one entry per straight side.

```ruby
map = "aa\nab".to_map
area = map.flood_pos(Vector.new(0, 0))
edges = map.area_edges(area)
edges.size                  # => 8
map.area_sides(edges).size  # => 6
```

#### `Map#shortest_path`

Returns the number of positions including the start, the path, and the positions as a set. `nil` if there is no way.

`block:` names values that stop the way. `skip_on:` decides with a lambda. Both are the fast way.

```ruby
map = "S.#\n..#\n#.E".to_map
from = Vector.new(0, 0)
to = Vector.new(2, 2)
map.shortest_path(from, to, block: '#')[0]    # => 5
map.shortest_path(from, to, block: '#')[1]    # => ["0_0", "1_0", "1_1", "1_2", "2_2"]
map.shortest_path(from, to, block: %w[# .])   # => nil
skip_on = ->(map:, pos:, dir:, path:, seen:, data:) { map[pos] == '#' }
map.shortest_path(from, to, skip_on: skip_on)[0]  # => 5
```

#### `Map#shortest_path` with costs

Collect the cost in `data[:cost]` and return the result in `stop_on`.

```ruby
map = "19\n11".to_map
skip_on = ->(map:, pos:, dir:, path:, seen:, data:) { data[:cost] += map[pos].to_i; false }
stop_on = ->(map:, pos:, path:, seen:, data:, cost_min:) { [path.size, path, seen, data[:cost]] }
size, path, seen, cost = map.shortest_path(map.start, map.stop, data: { cost: 0 }, skip_on: skip_on, stop_on: stop_on)
[path, cost]  # => [["0_0", "0_1", "1_1"], 2]
```

#### `Map#find_paths`

All ways until `stop_on` is true.

```ruby
map = "123\n654".to_map
stop_on = ->(map:, start:, path:, data:) { map[start] == '4' }
skip_on = ->(map:, from:, pos:, dir:, path:, data:) { map[pos].to_i != map[from].to_i + 1 }
map.find_paths(map.start, stop_on: stop_on, skip_on: skip_on)  # => {total: 1, total_destinations: 1, paths: [["0_0", "1_0", "2_0", "2_1"]]}
```

#### `Map#manhattan_paths`

The two ways with only one turn, without blocked ones.

```ruby
map = "..\n#.".to_map
map.manhattan_paths(map.start, map.stop).size  # => 1
```

#### `Map#select_pattern`

Finds text or a list of expressions in any direction.

```ruby
map = "M.S\n.A.\nM.S".to_map
found = map.select_pattern('MAS')
found.size                          # => 2
found[0][:from]                     # => Vector(0, 0)
found[0][:direction]                # => Vector(1, 1)
found[0][:list]                     # => [Vector(0, 0), Vector(1, 1), Vector(2, 2)]
map.select_pattern([/^M.S$/, /^.A.$/], directions: DIR_RIGHT, maxlength: 3).size  # => 1
```

#### `Map#push_dir`

Moves a field and everything of the pattern in front of it. Returns `nil` if it is blocked.

```ruby
map = "@O.#".to_map
map.push_dir(Vector.new(0, 0), DIR_RIGHT, 'O').to_2ds  # => ".@O#\n"
"@O#".to_map.push_dir(Vector.new(0, 0), DIR_RIGHT, 'O')  # => nil
```

#### `Map#squares`

Squares whose four corners are in the map. `rotate: true` also finds turned ones.

```ruby
map = "##\n##".to_map
map.squares.size                                                     # => 1
".#.\n#.#\n.#.".to_map.select_value('#').squares(rotate: true).size  # => 1
```

### Hashes

#### `Hash#sort_values`

```ruby
{ 'a' => 2, 'b' => 1 }.sort_values           # => {"b" => 1, "a" => 2}
{ 'a' => 1, 'b' => 2 }.sort_values { -_1 }   # => {"b" => 2, "a" => 1}
```

#### `Hash#map_values`

```ruby
{ 'a' => '1' }.map_values(&:to_i)  # => {"a" => 1}
```

#### `Hash#reverse`

All keys per value.

```ruby
{ 'a' => 1, 'b' => 2, 'c' => 1 }.reverse  # => {1 => ["a", "c"], 2 => ["b"]}
```

#### `Hash#+`

```ruby
{ 'a' => 1 } + { 'b' => 2 }  # => {"a" => 1, "b" => 2}
```

### Geometry

#### `Array#poligon_area`

Area of a closed path including its border. The first position has to be repeated at the end.

```ruby
path = [[0, 0], [2, 0], [2, 2], [0, 2], [0, 0]].map(&:to_vec)
path.poligon_area        # => 9.0
path.poligon_inner_area  # => 4
path.poligon_perimeter   # => 8.0
```

#### `Array#poligon_sides`

```ruby
[[0, 0], [2, 0]].map(&:to_vec).poligon_sides  # => [Vector(0, 0), Vector(1, 0), Vector(2, 0)]
```

#### `Array#rectangle_area`

Area between two corners, both included.

```ruby
[Vector.new(2, 5), Vector.new(11, 1)].rectangle_area  # => 50
```

#### `Box.new`

Box in three dimensions, from and to.

```ruby
Box.new(0, 0, 0, 2, 2, 2).overlaps?(Box.new(2, 2, 2, 3, 3, 3))  # => true
Box.new(0, 0, 0, 1, 1, 1).overlaps?(Box.new(2, 2, 2, 3, 3, 3))  # => false
```

### Graphs

#### `Graph.new`

Takes the neighbours of every node, as a list or with weights.

```ruby
Graph.new({ 'a' => %w[b], 'b' => [] }).graph  # => {"a" => ["b"], "b" => []}
```

#### `Graph#shortest_path`

Way with the lowest weight, in both directions.

```ruby
graph = Graph.new({ 'a' => { 'b' => 1, 'c' => 5 }, 'b' => { 'c' => 1 } })
way = graph.shortest_path('a', 'c')
way.path      # => ["a", "b", "c"]
way.distance  # => 2
```

#### `Graph#all_distances`

Steps from every node to every other one.

```ruby
Graph.new({ 'a' => %w[b], 'b' => %w[a c], 'c' => %w[b] }).all_distances['a']  # => {"a" => 0, "b" => 1, "c" => 2}
```

#### `Graph#find_paths`

```ruby
Graph.new({ 'a' => %w[b c], 'b' => %w[c], 'c' => [] }).find_paths('a', 'c')  # => Set[["a", "c"], ["a", "b", "c"]]
```

#### `Graph#count_paths`, `Graph#count_paths_with`

Only counts, much faster for big graphs. The second one wants to visit certain nodes.

```ruby
graph = { 'a' => %w[b c], 'b' => %w[d], 'c' => %w[d], 'd' => [] }
Graph.new(graph).count_paths('a', 'd')              # => 2
Graph.new(graph).count_paths_with('a', 'd', ['b'])  # => 1
```

#### `Graph#minimum_cut`

Weight of the cheapest cut into two parts, and one of the parts.

```ruby
Graph.new({ 'a' => { 'b' => 3 }, 'b' => { 'c' => 1 }, 'c' => { 'd' => 3 } }).minimum_cut[0]  # => 1
```

### Tools

#### `Heap.new`

Priority queue, `pop` returns the first entry according to the block.

```ruby
queue = Heap.new { |a, b| a[0] < b[0] }
queue << [3, 'c'] << [1, 'a']
queue.pop   # => [1, "a"]
queue.size  # => 1
```

#### `cache`

Remembers the result of the block for these arguments. `reset_cache` clears everything.

```ruby
def fib(n) = n < 2 ? n : cache(n) { fib(n - 1) + fib(n - 2) }
fib(80)  # => 23416728348467685
```

#### `while_stable`

Repeats the block as long as `stable` was called in it.

```ruby
x = 0
while_stable do
  x += 1
  stable if x < 5
end
x  # => 5
```

#### `Parallel.map`

Runs the block on all cores. `in_processes: 4` limits it. Changes to outer variables are lost, only the results count.
Also `Parallel.each` and `Parallel.flat_map`.

```ruby
Parallel.map([1, 2, 3]) { |n| n * n }  # => [1, 4, 9]
```

#### `Node.new`

Ring of linked nodes.

```ruby
node = Node.new(1)
node.insert(2)
node.next.value       # => 2
node.next.next.value  # => 1
node.next.delete      # => 2
```

#### `Z3::Solver.new`

Solves equations. `Z3::Optimize` also has `minimize` and `maximize`.

```ruby
solver = Z3::Solver.new
a = Z3.Int('a')
solver.assert(a * 3 + 1 == 10)
solver.satisfiable?     # => true
solver.model[a].to_i    # => 3
```

#### `Digest::MD5.hexdigest`

```ruby
Digest::MD5.hexdigest('abc')  # => "900150983cd24fb0d6963f7d28e17f72"
```

#### `all_chars`

In a `Helper` class, all letters from a to Z.

```ruby
all_chars.first(3)  # => ["a", "b", "c"]
```

### Known from Ruby

These work as in Ruby or Rails. Operators are not listed.

#### All values

`between?`, `clamp`, `class`, `clone`, `dup`, `each_entry`, `eql?`, `equal?`, `freeze`, `frozen?`, `hash`, `in?`, `inspect`, `instance_eval`, `instance_exec`, `instance_of?`, `instance_variable_defined?`, `instance_variable_get`, `instance_variable_set`, `instance_variables`, `is_a?`, `itself`, `kind_of?`, `method`, `nil?`, `object_id`, `public_send`, `respond_to?`, `send`, `tap`, `then`, `to_enum`, `to_s`, `try`, `yield_self`

#### Numbers

`abs`, `abs2`, `bit_length`, `ceil`, `chr`, `digits`, `div`, `downto`, `even?`, `fdiv`, `finite?`, `floor`, `gcd`, `infinite?`, `inspect`, `integer?`, `lcm`, `modulo`, `multiple_of?`, `nan?`, `negative?`, `next`, `nonzero?`, `odd?`, `ord`, `positive?`, `pow`, `pred`, `round`, `step`, `succ`, `times`, `to_f`, `to_i`, `to_int`, `to_s`, `truncate`, `upto`, `zero?`

#### Text

`bytes`, `capitalize`, `casecmp?`, `center`, `chars`, `chomp`, `chop`, `clear`, `concat`, `delete`, `delete_prefix`, `delete_suffix`, `downcase`, `each_char`, `each_line`, `empty?`, `end_with?`, `ends_with?`, `eql?`, `gsub`, `hex`, `include?`, `index`, `insert`, `length`, `ljust`, `lstrip`, `match`, `match?`, `next`, `ord`, `partition`, `prepend`, `replace`, `rindex`, `rjust`, `rpartition`, `rstrip`, `scan`, `size`, `slice`, `split`, `squeeze`, `squish`, `start_with?`, `starts_with?`, `strip`, `sub`, `succ`, `swapcase`, `to_c`, `to_f`, `to_i`, `to_s`, `to_str`, `to_sym`, `tr`, `tr_s`, `upcase`, `upcase?`, `upto`

#### Lists, hashes, sets and ranges

`all?`, `any?`, `chunk_while`, `collect`, `cycle`, `detect`, `drop`, `drop_while`, `each`, `each_cons`, `each_entry`, `each_pair`, `each_slice`, `each_with_index`, `each_with_object`, `entries`, `filter`, `filter_map`, `find`, `find_index`, `first`, `flat_map`, `force`, `group_by`, `in_groups_of`, `include?`, `index`, `index_by`, `index_with`, `inject`, `lazy`, `many?`, `max`, `max_by`, `maximum`, `member?`, `min`, `min_by`, `minimum`, `minmax`, `minmax_by`, `none?`, `one?`, `partition`, `reduce`, `reject`, `reverse_each`, `select`, `slice_when`, `sort`, `sort_by`, `sum`, `take`, `take_while`, `tally`, `to_set`, `uniq`, `zip`

#### Only lists

`append`, `assoc`, `bsearch`, `clear`, `collect!`, `combination`, `compact`, `compact!`, `compact_blank`, `concat`, `delete`, `delete_at`, `delete_if`, `difference`, `dig`, `each_index`, `empty?`, `excluding`, `fetch`, `fill`, `filter!`, `flatten`, `flatten!`, `insert`, `intersect?`, `join`, `keep_if`, `last`, `length`, `map!`, `minx`, `miny`, `permutation`, `pop`, `prepend`, `product`, `push`, `reject!`, `repeated_combination`, `repeated_permutation`, `replace`, `reverse!`, `rindex`, `rotate`, `rotate!`, `sample`, `select!`, `shift`, `shuffle`, `shuffle!`, `size`, `slice`, `slice!`, `sort!`, `sort_by!`, `third`, `to_ary`, `transpose`, `union`, `uniq!`, `unshift`, `values_at`, `without`

#### Only hashes

`clear`, `compact`, `delete`, `delete_if`, `dig`, `each_key`, `each_value`, `empty?`, `except`, `fetch`, `has_key?`, `has_value?`, `invert`, `keep_if`, `key`, `key?`, `length`, `merge`, `merge!`, `minx`, `miny`, `reject!`, `replace`, `select!`, `shift`, `size`, `slice`, `store`, `symbolize_keys`, `transform_keys`, `transform_values`, `transform_values!`, `update`, `value?`, `values`, `values_at`

#### Only sets

`add`, `add?`, `clear`, `delete`, `delete?`, `delete_if`, `difference`, `disjoint?`, `empty?`, `intersect?`, `length`, `merge`, `reject!`, `select!`, `shift`, `size`, `subset?`, `superset?`, `union`

#### Only ranges

`begin`, `bsearch`, `cover?`, `end`, `exclude_end?`, `last`, `length`, `overlap?`, `overlaps?`, `size`, `step`

#### Without a receiver

`Array`, `Float`, `Integer`, `String`, `abort`, `alias_method`, `attr`, `attr_accessor`, `attr_reader`, `attr_writer`, `binding`, `block_given?`, `catch`, `ddup`, `define_method`, `define_singleton_method`, `eval`, `exit`, `extend`, `format`, `include`, `lambda`, `load`, `loop`, `module_function`, `p`, `pp`, `prepend`, `print`, `printf`, `private`, `private_class_method`, `private_constant`, `proc`, `protected`, `public`, `puts`, `raise`, `rand`, `require`, `require_relative`, `reset_cache`, `sleep`, `sprintf`, `srand`, `stable`, `throw`, `unstable`

## Benchmark

With practically the same code, rusby is on average about 10.0 times as fast as Ruby 4.0.10. Compared are the Ruby
solutions in [advent-of-code](https://github.com/rolfschmidt/advent-of-code) with their ports in
[rusby-benchmark](https://github.com/rolfschmidt/rusby-benchmark).

| Year | Parts | Ruby | rusby | Factor |
|:----:|------:|-----:|------:|-------:|
| 2026 | 23 | 50.2 s | 2.7 s | 18.3x |
| 2025 | 23 | 31.8 s | 3.9 s | 8.1x |
| 2024 | 48 | 142.9 s | 17.9 s | 8.0x |
| 2023 | 43 | 113.1 s | 8.7 s | 12.9x |
| 2022 | 49 | 171.8 s | 19.1 s | 9.0x |
| 2019 | 32 | 82.3 s | 11.1 s | 7.4x |
| 2018 | 27 | 95.2 s | 7.4 s | 12.9x |
| 2017 | 48 | 125.9 s | 11.6 s | 10.9x |
| 2015 | 49 | 137.0 s | 12.0 s | 11.4x |
| **All** | **342** | **950.0 s** | **94.5 s** | **10.0x** |

Measured in December 2026, the best of up to ten runs for both, without the start of the program. Parts that take longer than a
minute in Ruby are left out. How it is measured: [rusby-benchmark](https://github.com/rolfschmidt/rusby-benchmark#how-it-is-measured).

## Contributing

rusby is a fun project for my own Advent of Code solutions. It is not meant to replace Ruby. It is unlikely that I
accept contributions, and nothing that makes the language slower in general. Feel free to fork it.

## License

[MIT](LICENSE)
