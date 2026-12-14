#!/usr/bin/env bash
# Parses pinned open-source VHDL projects and fails on any syntax error or
# round-trip mismatch. Then formats them, with the default config, a very
# different one and one with leading separators, and fails on any formatter
# error or output that changes when formatted again, also when only single
# lines are formatted. Then
# lints them and fails on more semantic errors than the known ones, and
# checks that re-analysis after edits, reusing the previous analysis,
# matches a full analysis. Last, parses, formats and lints Verilog and
# SystemVerilog projects the same way, fails on more warnings than the known
# ones, and documents them. Usage: scripts/corpus.sh [CACHE_DIR]
set -euo pipefail

cache=${1:-.corpus}
mkdir -p "$cache"
# Every project gets all of vfl's Verilog support, which is off by default.
printf '[verilog]\nmode = "full"\n' >"$cache/vfl.toml"

# name  url  commit
repos=(
  "OSVVM   https://github.com/OSVVM/OSVVM.git          716d751566b4fb6479f69c38cc01790744c911b7"
  "UVVM    https://github.com/UVVM/UVVM.git            90d56e93c542bf0d5e2ab9f791cc7395bd1aa896"
  "vunit   https://github.com/VUnit/vunit.git          98063a438c957c5627d0003ca476bd4c4913ff64"
  "neorv32 https://github.com/stnolting/neorv32.git    b2620454ebb2407e81a6a1965ef52e2a860b0432"
  "ghdl    https://github.com/ghdl/ghdl.git            2c451de76b07b73fd338c91d68fd5cefcb152512"
  "sv-tests         https://github.com/chipsalliance/sv-tests.git       15490e95fd978ada1c1dc59b7c4b53a7edb23b78"
  "picorv32         https://github.com/YosysHQ/picorv32.git             ef203c2b0a3fb793280f5114941416c425c5b461"
  "verilog-ethernet https://github.com/alexforencich/verilog-ethernet.git 77320a9471d19c7dd383914bc049e02d9f4f1ffb"
  "common_cells     https://github.com/pulp-platform/common_cells.git   e73baaec2ca665cd80c3c384e9258e35242b829c"
  "ibex             https://github.com/lowRISC/ibex.git                 af456e25575013668ab56725268126f6b0feca35"
  "cva6             https://github.com/openhwgroup/cva6.git             81245a47fad8fe1a5d562d953ef2662e099def76"
)

for entry in "${repos[@]}"; do
  read -r name url commit <<<"$entry"
  dir="$cache/$name"
  if [ "$(git -C "$dir" rev-parse HEAD 2>/dev/null)" != "$commit" ]; then
    rm -rf "$dir"
    git init -q "$dir"
    git -C "$dir" fetch -q --depth 1 "$url" "$commit"
    git -C "$dir" checkout -q FETCH_HEAD
  fi
done

cargo build --release -q -p vfl-syntax --example parse_corpus
cargo build --release -q -p vfl-verilog-syntax --example verilog_corpus
cargo build --release -q -p vfl-fmt --example fmt_corpus
cargo build --release -q -p vfl-cli
cargo build --release -q -p vfl-sema --example sema_corpus
target=${CARGO_TARGET_DIR:-target}
run=$target/release/examples/parse_corpus
fmt=$target/release/examples/fmt_corpus
status=0

# OSVVM uses VHDL-2019 in a few packages; its *_template.vhd files hold `$` placeholders.
$run --quiet --std 2019 --exclude _template "$cache/OSVVM" || status=1
$run --quiet --std 2008 "$cache/UVVM" || status=1
$run --quiet --std 2008 "$cache/vunit" || status=1
$run --quiet --std 2008 "$cache/neorv32" || status=1
# The VESTS VHDL-93 conformance suite (compliant tests only). One file is
# an incomplete book excerpt and does not parse.
vests=(
  "$cache/ghdl/testsuite/vests/vhdl-93/ashenden/compliant"
  "$cache/ghdl/testsuite/vests/vhdl-93/billowitch/compliant"
  "$cache/ghdl/testsuite/vests/vhdl-93/clifton-labs/compliant"
)
$run --quiet --std 93 --exclude ch_18_fg_18_09 "${vests[@]}" || status=1
# The whole GHDL test suite, broken files included: nothing may panic or
# fail to round-trip.
$run --quiet --allow-errors "$cache/ghdl/testsuite" || status=1

# Formatting. The output must parse to the same tokens and comments, and
# formatting it again must change nothing. Files with syntax errors are skipped.
# `--ranges` also formats single lines of each file, which must be
# idempotent and leave the file formatting to the same text.
alt_config=$(mktemp)
trap 'rm -f "$alt_config"' EXIT
printf '%s\n' \
  '[format]' \
  'keyword_case = "upper"' \
  'identifier_case = "lower"' \
  'use_tabs = true' \
  'indent = 4' \
  'end_label = "add"' \
  'end_keyword = "add"' \
  'max_width = 60' \
  'interface_list = "preserve"' \
  'association_list = "expand"' \
  'close_paren = "attached"' \
  'case_alternative = "break"' \
  'operator_position = "trailing"' \
  '[format.align]' \
  'scope = "contiguous"' \
  'block_boundary = "never"' \
  '[format.declaration_case]' \
  'constant = "upper"' \
  'generic = "upper"' \
  'enum_literal = "upper"' \
  '[format.blank_lines]' \
  'after_begin = 0' \
  'before_end = { max = 0 }' \
  'before_process = { min = 1 }' \
  'between_declaration_groups = 1' \
  '[format.verilog]' \
  'begin = "same-line"' \
  'else = "same-line"' >"$alt_config"
# Leading separators, with lists broken up and laid out as written.
leading_config=$(mktemp)
trap 'rm -f "$alt_config" "$leading_config"' EXIT
printf '%s\n' \
  '[format]' \
  'style = "leading-comma"' \
  'max_width = 60' \
  'operator_position = "leading"' \
  'association_list = "preserve"' \
  '[format.verilog]' \
  'begin = "own-line"' \
  'else = "own-line"' >"$leading_config"
for config in "" "--config $alt_config" "--config $leading_config"; do
  # shellcheck disable=SC2086 # $config is meant to split.
  {
    $fmt --quiet --ranges $config --std 2019 --exclude _template "$cache/OSVVM" || status=1
    $fmt --quiet --ranges $config --std 2008 "$cache/UVVM" "$cache/vunit" "$cache/neorv32" || status=1
    $fmt --quiet $config --std 93 "${vests[@]}" || status=1
    $fmt --quiet $config "$cache/ghdl/testsuite" || status=1
  }
done

# Linting. Each project is analyzed as a whole, with zero configuration.
# The known semantic errors are real: OSVVM's demos call a removed `print`
# and a deprecated package names another package (missing-body, end-name),
# UVVM's testbenches name DUTs that are not in the repository and one of its
# templates names what each VVC provides, VUnit's OSVVM submodule is
# not checked out, and the body of `write_to_log` in one of its examples
# lacks two parameters of the declaration (conformance).
vfl=$(cd "$target/release" && pwd)/vfl
lint_errors() {
  (cd "$1" && "$vfl" lint --output-format concise 2>/dev/null || true) |
    grep -c ': error\[sema/' || true
}
for expected in "OSVVM 11" "UVVM 5" "vunit 38" "neorv32 0"; do
  read -r name known <<<"$expected"
  found=$(lint_errors "$cache/$name")
  if [ "$found" -gt "$known" ]; then
    echo "$name: $found semantic errors, expected at most $known" >&2
    (cd "$cache/$name" && "$vfl" lint --output-format concise 2>/dev/null | grep ': error\[sema/' >&2) || true
    status=1
  fi
done
# Library lists that are stale or wrong: vfl merges them with the code
# file by file, so these must stay as clean as the projects' own lists.
broken=$(mktemp -d)
trap 'rm -rf "$alt_config" "$leading_config" "$broken"' EXIT
variant() {
  mkdir -p "$broken/$1/.git"
  git -C "$cache/$2" archive HEAD | tar -x -C "$broken/$1"
}
uvvm_list=$cache/UVVM/vhdl_ls.toml
# A library renamed since the list was written.
variant uvvm-renamed UVVM
sed 's/^uvvm_util.files/uvvm_util_v1.files/' "$uvvm_list" >"$broken/uvvm-renamed/vhdl_ls.toml"
# A list written for another directory.
variant uvvm-moved UVVM
sed "s#^'#'old/#" "$uvvm_list" >"$broken/uvvm-moved/vhdl_ls.toml"
# An old build script naming another library.
variant neorv32-old neorv32
printf 'read_vhdl -library neorv32_old [glob rtl/core/*.vhd]\n' >"$broken/neorv32-old/old_build.tcl"
for expected in "uvvm-renamed 5" "uvvm-moved 5" "neorv32-old 0"; do
  read -r name known <<<"$expected"
  found=$(lint_errors "$broken/$name")
  if [ "$found" -gt "$known" ]; then
    echo "$name: $found semantic errors, expected at most $known" >&2
    status=1
  fi
done
# Incremental analysis: after edits to a spread of files, reusing the
# previous analysis must give exactly what a full analysis gives.
cargo build --release -q -p vfl-sema --example incremental_corpus
inc=$target/release/examples/incremental_corpus
$inc --files 4 "$cache/neorv32" "$cache/vunit" "$cache/UVVM" || status=1
$inc --files 4 --std 2019 "$cache/OSVVM" || status=1
$inc --files 8 --std 93 "${vests[@]}" || status=1

# Nothing may panic on the whole GHDL test suite.
$target/release/examples/sema_corpus "$cache/ghdl/testsuite" >/dev/null || status=1

# Documentation, in both formats, of every project and of the GHDL test
# suite, broken files included: nothing may fail or panic.
doc_out=$(mktemp -d)
for project in OSVVM UVVM vunit neorv32 ghdl/testsuite; do
  for format in html markdown; do
    "$vfl" doc "$cache/$project" --format "$format" -o "$doc_out/$format" >/dev/null 2>&1 || {
      echo "$project: vfl doc --format $format failed" >&2
      status=1
    }
    rm -rf "${doc_out:?}/$format"
  done
done
rm -rf "$doc_out"

# Verilog and SystemVerilog. The sv-tests suite (its `:defines:` honoured,
# tests that must fail allowed to) and the RTL of real designs parse without
# errors. The whole of ibex and cva6, testbenches and templates included,
# and prefixes of every file as typed in an editor, must not panic and must
# round-trip. verilog-ethernet's example designs hold symlink loops.
vrun=$target/release/examples/verilog_corpus
$vrun --quiet --sv-tests "$cache/sv-tests/tests" || status=1
$vrun --quiet "$cache/picorv32" "$cache/verilog-ethernet/rtl" "$cache/verilog-ethernet/lib" \
  "$cache/common_cells" "$cache/ibex/rtl" "$cache/ibex/vendor/lowrisc_ip/ip" \
  "$cache/cva6/core" "$cache/cva6/vendor" || status=1
$vrun --quiet --allow-errors --prefixes 10 "$cache/ibex" "$cache/cva6" || status=1
"$vfl" check "$cache/picorv32" "$cache/common_cells" >/dev/null || status=1
# Formatting Verilog and SystemVerilog, as for VHDL above: whole files and
# single lines, with both configs. Files with syntax errors are skipped.
for config in "" "--config $alt_config" "--config $leading_config"; do
  # shellcheck disable=SC2086 # $config is meant to split.
  $fmt --quiet --ranges --verilog $config "$cache/sv-tests/tests" "$cache/picorv32" \
    "$cache/verilog-ethernet/rtl" "$cache/verilog-ethernet/lib" "$cache/common_cells" \
    "$cache/ibex" "$cache/cva6" || status=1
done

# Linting Verilog and SystemVerilog, each project as a whole. The known
# semantic errors are real: verilog-ethernet passes ssio_sdr_in an
# IODDR_STYLE parameter it does not have, a deprecated common_cells file and
# cva6's PMP testbench pass parameters their modules no longer have. The
# whole of ibex and cva6, testbenches included, must not panic.
#
# The known warnings (the third number) were each read against the code and
# are what the rules mean to report: values cut or extended by an assignment,
# signals and constants nothing uses, modules of the same name in the many
# testbenches of picorv32 and the configurations of cva6, blocking assignments
# and latches in simulation models, states nothing reaches, vectors
# synchronized bit by bit, includes and macros only a build script provides,
# `case` statements without `default` (style/case-others, on in recommended).
# A change that adds a warning here is a false positive until it is read the
# same way; one that removes some lowers the number.
for expected in "picorv32 0 203" "verilog-ethernet/rtl 2 202" "common_cells 1 27" \
  "ibex/rtl 0 1" "cva6/core 3 99"; do
  read -r name known known_warnings <<<"$expected"
  findings=$(cd "$cache/$name" && "$vfl" lint --output-format concise 2>/dev/null || true)
  found=$(grep -c ': error\[sema/' <<<"$findings" || true)
  if [ "$found" -gt "$known" ]; then
    echo "$name: $found semantic errors, expected at most $known" >&2
    grep ': error\[sema/' <<<"$findings" >&2 || true
    status=1
  fi
  found=$(grep -c ': warning\[' <<<"$findings" || true)
  if [ "$found" -gt "$known_warnings" ]; then
    echo "$name: $found warnings, expected at most $known_warnings; by rule:" >&2
    grep -o ': warning\[[^]]*\]' <<<"$findings" | sort | uniq -c | sort -rn >&2 || true
    status=1
  fi
done
for project in ibex cva6; do
  code=0
  (cd "$cache/$project" && "$vfl" lint >/dev/null 2>&1) || code=$?
  if [ "$code" -gt 1 ]; then
    echo "$project: vfl lint failed with status $code" >&2
    status=1
  fi
done

# Compile order of SystemVerilog: real designs have no cycle, and a top keeps
# its packages, each before the files that import it.
for project in ibex cva6 common_cells; do
  if ! "$vfl" order "$cache/$project" >/dev/null 2>&1; then
    echo "$project: vfl order failed or found a cycle" >&2
    status=1
  fi
done
# Documentation, specifications and a simulator script of the whole of ibex
# and cva6: nothing may fail or panic, and each file counted is on disk (two
# pages or diagrams of one name would overwrite each other).
doc_out=$(mktemp -d)
for project in ibex cva6; do
  for command in "doc --format html" "doc --format markdown" "spec"; do
    # shellcheck disable=SC2086 # $command is meant to split.
    "$vfl" $command "$cache/$project" -o "$doc_out/out" >/dev/null 2>"$doc_out/log" || {
      echo "$project: vfl $command failed" >&2
      status=1
    }
    counted=$(sed -n 's/.* \([0-9][0-9]*\) files written to .*/\1/p' "$doc_out/log")
    written=$(find "$doc_out/out" -type f 2>/dev/null | wc -l)
    if [ "${counted:-0}" -ne "$written" ]; then
      echo "$project: vfl $command counts ${counted:-0} files and wrote $written" >&2
      status=1
    fi
    rm -rf "${doc_out:?}/out"
  done
  if ! "$vfl" order -f questa "$cache/$project" >/dev/null 2>&1; then
    echo "$project: vfl order -f questa failed" >&2
    status=1
  fi
done
rm -rf "$doc_out"
order=$("$vfl" order --top ibex_top "$cache/ibex" 2>/dev/null || true)
package=$(grep -n 'rtl/ibex_pkg.sv$' <<<"$order" | cut -d: -f1 || true)
user=$(grep -n 'rtl/ibex_alu.sv$' <<<"$order" | cut -d: -f1 || true)
if [ -z "$package" ] || [ -z "$user" ] || [ "$package" -gt "$user" ]; then
  echo "ibex: vfl order --top ibex_top does not put ibex_pkg.sv before ibex_alu.sv" >&2
  status=1
fi

exit $status
