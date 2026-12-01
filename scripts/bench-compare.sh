#!/usr/bin/env bash
# Compare this working tree's benchmarks against another revision, back to back.
#
#   ./scripts/bench-compare.sh                    # against origin/main
#   ./scripts/bench-compare.sh v1.2.0             # against a tag
#   THRESHOLD=15 ./scripts/bench-compare.sh       # allow 15% instead of 10%
#   REPORT=bench-report.md ./scripts/bench-compare.sh   # also write a Markdown table
#
# ## Why back to back
#
# Criterion's absolute numbers are a property of the machine as much as of the
# code: the same commit benchmarked on two different runners, or on one runner
# an hour apart, differs by tens of percent. Thermal state, a noisy neighbour,
# and a different CPU model all move it. A gate that compared today's number
# against a stored one would therefore fire constantly and mean nothing.
#
# What *is* comparable is two revisions measured on the same machine within the
# same minutes. This script arranges exactly that: it checks the baseline out
# into a temporary git worktree, benchmarks it, benchmarks the current tree,
# and compares the two runs Criterion just made. Nothing is stored between
# invocations and nothing is compared across machines.
#
# ## What it reports
#
# Criterion calculates the mean change and its confidence interval. Cases that
# clear THRESHOLD on the first pass are measured again in PR-before-baseline
# order with the same binaries. A regression must clear THRESHOLD both times.
#
# ## Why the confidence interval and not just the point estimate
#
# Criterion reports a mean change *and* a confidence interval for it. The point
# estimate alone does not say whether the number means anything: +10.3% with an
# interval spanning -5%..+25% is a measurement that could not tell the two
# revisions apart, and failing on it reports a regression that was never
# observed. On a shared CI runner that is the common case, not the rare one.
#
# Each pass qualifies only when both the mean change and the 95% interval's
# lower bound clear the threshold. If only the first pass qualifies, the report
# marks the result inconclusive. An initial point estimate above the threshold
# whose interval reaches below it is still marked `noisy`.
#
# ## The Markdown report
#
# `REPORT=<path>` additionally writes every benchmark's change as a Markdown
# table — not just the ones over THRESHOLD, so a reviewer sees the whole
# picture rather than only what failed. It is written whether the comparison
# passes, fails, or (see below) cannot be made at all, so CI can attach it to
# a job summary unconditionally.

set -euo pipefail

baseline_ref="${1:-origin/main}"
threshold="${THRESHOLD:-10}"
report_path="${REPORT:-}"
repository_root="$(git rev-parse --show-toplevel)"
cd "$repository_root"

if ! git rev-parse --verify --quiet "$baseline_ref" >/dev/null; then
  printf 'bench-compare: %s is not a revision in this repository\n' "$baseline_ref" >&2
  exit 2
fi

worktree="$(mktemp -d "${TMPDIR:-/tmp}/paredit-bench-baseline.XXXXXX")"
cleanup() {
  git worktree remove --force "$worktree" 2>/dev/null || rm -rf "$worktree"
}
trap cleanup EXIT

printf 'bench-compare: baseline %s -> %s\n' "$baseline_ref" "$worktree"
git worktree add --detach --quiet "$worktree" "$baseline_ref"

# Both runs share a Criterion data directory for each target. Their build
# directories must be separate.
#
# Sharing `CARGO_TARGET_DIR` did both at once, and the second half is wrong.
# The two trees hold packages of the same name and version — `paredit-core-syntax
# v1.2.1` is `paredit-core-syntax v1.2.1` in each — so the baseline's build
# lands on the same artifact filenames as the working tree's, and whichever ran
# first wins. It ran first, so the working tree linked the *baseline's* library.
#
# That is invisible while a branch only changes function bodies: the stale
# rlib has the same shape and links fine, and the numbers it produces are the
# baseline's, silently. It becomes visible the moment a branch adds a new item
# to a core package that a new member imports — which is how it was found
# (`selector::rewrite`, added for `query replace`): the working-tree build
# failed with `no plan_rewrite in selector`, naming a module that is right
# there in the source.
#
# Criterion reads `CRITERION_HOME` in preference to `$CARGO_TARGET_DIR/criterion`.
# Keeping data per target identifies the executable for each case.
#
# The cost is that the baseline no longer reuses the working tree's compiled
# third-party dependencies and builds its own copy — a few minutes on a cold
# CI runner. That is the right trade: the alternative shares the dependencies
# *and* the local packages, and there is no way to have only the first. CI now
# caches both builds' `CARGO_TARGET_DIR`s across runs (see ci.yml), so a warm
# cache mostly avoids paying that cost again; a cold cache (a new base commit,
# or a `Cargo.lock` change) still pays it in full.
export CRITERION_HOME="$repository_root/target/criterion"

# `target/` (which `$CRITERION_HOME` lives under) is now one of the things CI
# caches across runs. Criterion's own saved baselines have no fingerprint- or
# mtime-based staleness check the way a compiled artifact does - the
# comparison at the bottom of this script just walks whatever
# `change/estimates.json` files already exist - so a `bench-compare-base`
# entry left over from an *earlier* push to the same PR (e.g. a benchmark
# renamed or removed since) would otherwise sit there and could get compared
# against silently instead of being reported as missing. That would violate
# this script's own rule from the top of the file: "nothing is stored between
# invocations." Wiping it here, unconditionally, restores that rule regardless
# of what `actions/cache` restored into `target/`; it is a tiny fraction of
# the directory's size, so this costs nothing on a cache hit.
rm -rf "$CRITERION_HOME"

# The baseline's build output lives outside the ephemeral `$worktree` on
# purpose: that directory is `git worktree remove --force`d on exit (see the
# `cleanup` trap above), which would delete a `$worktree/target` build cache
# right along with the checkout. A separate, stable path survives the
# worktree's lifecycle and gives CI something fixed to point `actions/cache`
# at across runs, instead of paying this script's own "few minutes on a cold
# CI runner" cost on every single invocation.
#
# That path is now fixed rather than randomized, unlike `$worktree` above -
# safe under CI (one job per runner) and under a single local invocation, but
# two concurrent local invocations of this script would collide on it. Set
# `BENCH_BASELINE_TARGET_DIR` to something else if running more than one at
# once.
baseline_target_dir="${BENCH_BASELINE_TARGET_DIR:-${TMPDIR:-/tmp}/paredit-bench-baseline-target}"

# Extra Criterion arguments, for a smoke run that does not take ten minutes:
#
#   BENCH_ARGS='--sample-size 10 --measurement-time 1' ./scripts/bench-compare.sh
#
# Deliberately not the default. A short measurement widens the confidence
# interval, and a gate whose threshold is smaller than its own noise floor
# reports regressions that are not there.
read -r -a bench_args <<<"${BENCH_ARGS:-}"

# The Criterion targets, named explicitly rather than selected with `--benches`.
#
# `--benches` also builds the library and binary targets, whose default libtest
# harness has no benchmarks and rejects `--save-baseline` outright. `bench =
# false` on those targets fixes it for *this* revision — and the baseline
# revision is an older checkout that may not carry the fix, which is precisely
# the case a comparison script has to survive.
bench_targets=()
while IFS= read -r name; do
  bench_targets+=(--bench "$name")
done < <(sed -n '/^\[\[bench\]\]/,/^$/ s/^name = "\(.*\)"/\1/p' Cargo.toml)

if [ "${#bench_targets[@]}" -eq 0 ]; then
  printf 'bench-compare: no [[bench]] targets declared in Cargo.toml\n' >&2
  exit 2
fi

# Both revisions are built with *this* script's bench profile, whatever each
# one's own Cargo.toml happens to declare.
#
# The baseline is an older checkout, and before `[profile.bench]` existed it
# inherited `[profile.release]` — fat LTO, one codegen unit. A comparison
# across that boundary would have built the two sides with different
# optimisation and then reported the difference as a change in the code, which
# is the one thing this script exists to avoid. Pinning the profile here makes
# it a property of the comparison rather than of the revision, which is also
# what lets an old tag be compared at all.
#
# A caller who wants to measure something else still can; these only fill in a
# default. See `[profile.bench]` in Cargo.toml for why these values.
export CARGO_PROFILE_BENCH_LTO="${CARGO_PROFILE_BENCH_LTO:-thin}"
export CARGO_PROFILE_BENCH_CODEGEN_UNITS="${CARGO_PROFILE_BENCH_CODEGEN_UNITS:-4}"

python3 - "$CRITERION_HOME" "$threshold" "$baseline_ref" "$report_path" \
  "$worktree" "$baseline_target_dir" "${#bench_targets[@]}" \
  "${bench_targets[@]}" "${bench_args[@]}" <<'PYTHON'
import json
import math
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

root, threshold, baseline_ref, report_path, worktree, baseline_target_dir, target_arg_count = sys.argv[1:8]
criterion_root = Path(root)
baseline = Path(worktree)
working_tree = Path.cwd()
baseline_env = dict(os.environ, CARGO_TARGET_DIR=baseline_target_dir)
working_env = dict(os.environ)
target_arg_count = int(target_arg_count)
target_args = sys.argv[8:8 + target_arg_count]
targets = sorted(target_args[1::2])
bench_args = sys.argv[8 + target_arg_count:]
base_name = "bench-compare-base"
pr_name = "bench-compare-pr"


def write_report(body):
    if report_path:
        try:
            Path(report_path).write_text(
                f"## Benchmark comparison: {baseline_ref} vs working tree\n\n{body}\n",
                encoding="utf-8",
            )
        except OSError as error:
            print(f"bench-compare: measurement error writing report {report_path}: {error}", file=sys.stderr)
            sys.exit(2)


def build(tree, env):
    output = subprocess.check_output(
        ["cargo", "bench", "--quiet", "--no-run", "--message-format=json-render-diagnostics",
         "--package", "paredit-cli", *target_args],
        cwd=tree, env=env, text=True,
    )
    binaries = {}
    for line in output.splitlines():
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        if message["reason"] == "compiler-artifact" and message.get("executable"):
            target = message["target"]
            if "bench" in target["kind"] and target["name"] in targets:
                binaries[target["name"]] = tree / message["executable"]
    missing = set(targets) - binaries.keys()
    if missing:
        raise ValueError(f"Cargo did not build benchmark targets: {', '.join(sorted(missing))}")
    return binaries


def run(binary, tree, env, data, *args):
    env = dict(env, CRITERION_HOME=str(data))
    # Match the workspace's Cargo environment when invoking the bench directly.
    env.setdefault("RUST_MIN_STACK", "8388608")
    subprocess.run([binary, "--bench", *args], cwd=tree, env=env, stdout=subprocess.DEVNULL, check=True)


def measure(tree, env, *args):
    binaries = build(tree, env)
    for target in targets:
        run(binaries[target], tree, env, criterion_root / target, *args, *bench_args)
    return binaries


def read_change(path):
    mean = json.loads(path.read_text(encoding="utf-8"))["mean"]
    interval = mean["confidence_interval"]
    point = float(mean["point_estimate"])
    lower = float(interval["lower_bound"])
    upper = float(interval["upper_bound"])
    if (interval["confidence_level"] != 0.95 or lower > upper
            or not all(map(math.isfinite, (point, lower, upper)))):
        raise ValueError(f"invalid 95% confidence interval in {path}")
    return point * 100, lower * 100


def exact_args(case):
    # Criterion takes one positional filter. Keep the options that controlled
    # the first measurement and replace only its filter.
    value_options = {
        "--color", "--colour", "--format", "--profile-time", "--sample-size",
        "--warm-up-time", "--measurement-time", "--nresamples", "--noise-threshold",
        "--confidence-level", "--significance-level", "--plotting-backend", "--output-format",
    }
    options = []
    remaining = iter(bench_args)
    for arg in remaining:
        if arg == "--":
            break
        if arg.startswith("-") and arg not in ("-", "--exact"):
            options.append(arg)
            if arg in value_options or re.fullmatch(r"-[nv]*c", arg):
                options.append(next(remaining))
    return [*options, "--exact", "--", case]


def benchmark_id(case_dir, saved_as):
    path = case_dir / saved_as / "benchmark.json"
    name = json.loads(path.read_text(encoding="utf-8"))["full_id"]
    if not isinstance(name, str) or not name:
        raise ValueError(f"missing benchmark ID in {path}")
    return name


def confirm(target, case, base_binaries, pr_binaries):
    args = exact_args(case)
    with tempfile.TemporaryDirectory(prefix="recheck-", dir=criterion_root) as scratch:
        data = Path(scratch)
        run(pr_binaries[target], working_tree, working_env, data, "--save-baseline", pr_name, *args)
        run(base_binaries[target], baseline, baseline_env, data, "--save-baseline", base_name, *args)
        # Reuse the saved PR samples as the numerator, even though they ran first.
        run(
            pr_binaries[target], working_tree, working_env, data,
            "--baseline", base_name, "--load-baseline", pr_name, *args,
        )
        changes = list(data.rglob("change/estimates.json"))
        if len(changes) != 1:
            raise ValueError(f"expected one recheck result, found {len(changes)}")
        result = changes[0]
        for saved_as in (pr_name, base_name):
            if benchmark_id(result.parent.parent, saved_as) != case:
                raise ValueError(f"recheck result does not match {case}")
        return read_change(result)


def exceeds(values):
    point, lower = values
    return point > threshold and lower > threshold


def report_rows(rows):
    body = [
        "| Benchmark | Initial change | Initial lower | Recheck change | Recheck lower | Status |",
        "| --- | ---: | ---: | ---: | ---: | --- |",
    ]
    for name, initial, recheck, status in rows:
        point, lower = initial
        again, again_lower = (f"{v:+.1f}%" for v in recheck) if recheck is not None else ("", "")
        body.append(f"| `{name}` | {point:+.1f}% | {lower:+.1f}% | {again} | {again_lower} | {status} |")
        if status:
            suffix = f", recheck {again} (at least {again_lower})" if recheck is not None else ""
            print(f"  {status}  {point:+.1f}%  {name} (at least {lower:+.1f}%{suffix})")
    slower = sum(status == "SLOWER" for _, _, _, status in rows)
    noisy = sum(status == "noisy" for _, _, _, status in rows)
    pending = sum(status == "inconclusive" for _, _, _, status in rows)
    errors = sum(status == "measurement error" for _, _, _, status in rows)
    summary = (
        f"{len(rows)} benchmark(s) compared at the {threshold:g}% threshold, "
        f"{slower} confirmed slower, {pending} inconclusive, {noisy} noisy, "
        f"{errors} measurement error(s)."
    )
    print(f"bench-compare: {summary}")
    write_report("\n".join([
        *body, "", summary, "",
        "Lower values are the lower bounds of the 95% confidence intervals.",
        "The recheck measures the working tree first. Both changes are relative to the baseline.",
    ]))
    return 2 if errors else int(slower > 0)


measurement_errors = (subprocess.CalledProcessError, OSError, KeyError, TypeError, ValueError)
try:
    threshold = float(threshold)
    if not math.isfinite(threshold):
        raise ValueError("THRESHOLD must be finite")
except ValueError as error:
    print(f"bench-compare: {error}", file=sys.stderr)
    sys.exit(2)

print("bench-compare: measuring baseline", flush=True)
try:
    base_binaries = measure(baseline, baseline_env, "--save-baseline", base_name)
except measurement_errors as error:
    # A baseline that cannot build or run gives no verdict on the change.
    print(f"bench-compare: the baseline ({baseline_ref}) could not be benchmarked: {error}", file=sys.stderr)
    write_report("The baseline could not be benchmarked, so nothing was compared. See the job log.")
    sys.exit(0)

print("bench-compare: measuring working tree", flush=True)
try:
    pr_binaries = measure(working_tree, working_env, "--baseline", base_name)
    comparisons = [
        (target, path.parent.parent, read_change(path))
        for target in targets
        for path in (criterion_root / target).rglob("change/estimates.json")
    ]
    if not comparisons:
        raise ValueError("no comparisons found; did both runs execute?")
except measurement_errors as error:
    print(f"bench-compare: measurement error: {error}", file=sys.stderr)
    write_report(f"Measurement error: {error}")
    sys.exit(2)

rows = []
for target, case_dir, initial in sorted(comparisons, key=lambda entry: -entry[2][0]):
    name = case_dir.relative_to(criterion_root / target).as_posix()
    recheck = None
    status = ""
    if exceeds(initial):
        try:
            name = benchmark_id(case_dir, "new")
            print(f"bench-compare: rechecking {name} (working tree first)", flush=True)
            recheck = confirm(target, name, base_binaries, pr_binaries)
            status = "SLOWER" if exceeds(recheck) else "inconclusive"
        except measurement_errors as error:
            print(f"bench-compare: measurement error for {name}: {error}", file=sys.stderr)
            status = "measurement error"
    elif initial[0] > threshold:
        status = "noisy"
    elif initial[0] < -threshold:
        status = "faster"
    rows.append((name, initial, recheck, status))

sys.exit(report_rows(rows))
PYTHON
