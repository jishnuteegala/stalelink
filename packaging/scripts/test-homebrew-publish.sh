#!/usr/bin/env bash
set -euo pipefail

root=$(git rev-parse --show-toplevel)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
workflow="$root/.github/workflows/publish-homebrew.yml"
publish_script="$root/packaging/scripts/publish-homebrew.sh"
node "$root/packaging/scripts/test-homebrew-workflow.js" "$workflow"

formula="$tmp/stalelink.rb"
printf 'class Stalelink < Formula\nend\n' > "$formula"
seed="$tmp/seed-tap"
git init -q "$seed"
git -C "$seed" config user.name test
git -C "$seed" config user.email test@example.com
git -C "$seed" commit --allow-empty -q -m initial

shims="$tmp/shims"
mkdir -p "$shims"
cat > "$shims/git" <<'SHIM'
#!/usr/bin/env bash
set -euo pipefail
printf 'git %s\n' "$*" >> "$SHIM_LOG_DIR/git.log"
if [[ ${1:-} == clone ]]; then
  if [[ $# -ne 3 ]]; then
    printf 'unexpected git clone arity\n' >&2
    exit 99
  fi
  if [[ $2 != "https://x-access-token:${GH_TOKEN}@github.com/jishnuteegala/homebrew-tap.git" ]]; then
    printf 'unexpected tap clone URL\n' >&2
    exit 99
  fi
  printf '%s\n' "$3" >> "$SHIM_LOG_DIR/clone-targets"
  exec "$REAL_GIT" clone "$REMOTE_TAP" "$3"
fi
if [[ ${1:-} == -C && ${3:-} == push ]]; then
  printf '%s\n' "$2" >> "$SHIM_LOG_DIR/push-targets"
  if [[ $# -gt 3 && ${4:-} != origin ]]; then
    printf 'push must use the cloned origin, not an explicit destination\n' >&2
    exit 99
  fi
  origin=$("$REAL_GIT" -C "$2" config --get remote.origin.url 2>/dev/null || true)
  if [[ $origin != "$REMOTE_TAP" ]]; then
    printf 'push origin is outside the fixture tap\n' >&2
    exit 99
  fi
  exec "$REAL_GIT" "$@"
fi
exec "$REAL_GIT" "$@"
SHIM
cat > "$shims/gh" <<'SHIM'
#!/usr/bin/env bash
set -euo pipefail
printf 'gh %s\n' "$*" >> "$SHIM_LOG_DIR/gh.log"
if [[ $# -ne 9 || ${1:-} != release || ${2:-} != download || ${3:-} != "$TAG" ]]; then
  printf 'unexpected gh invocation: %s\n' "$*" >&2
  exit 99
fi
shift 3
repo= pattern= dir=
while [[ $# -gt 0 ]]; do
  case $1 in
    --repo|--pattern|--dir)
      if [[ $# -lt 2 ]]; then
        printf 'unexpected gh flag arity: %s\n' "$*" >&2
        exit 99
      fi
      case $1 in
        --repo) repo=$2 ;;
        --pattern) pattern=$2 ;;
        --dir) dir=$2 ;;
      esac
      shift 2
      ;;
    *)
      printf 'unexpected gh flag: %s\n' "$*" >&2
      exit 99
      ;;
  esac
done
if [[ $repo != jishnuteegala/stalelink || $pattern != stalelink.rb || $dir != . ]]; then
  printf 'unexpected gh download target: %s\n' "$*" >&2
  exit 99
fi
cp "$FIXTURE_FORMULA" stalelink.rb
SHIM
chmod +x "$shims/git" "$shims/gh"
real_git=$(command -v git)

canonical_path() {
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -m "$1"
  else
    (cd "$1" && pwd -P)
  fi
}

exercise_homebrew_publish() {
  local name=$1 script_source=$2
  local log="$tmp/$name-log" workspace="$tmp/$name-workspace" remote="$tmp/$name-remote.git"
  git clone --bare --quiet "$seed" "$remote"
  remote=$(canonical_path "$remote")
  mkdir -p "$log" "$workspace/packaging/scripts"
  cp "$root/packaging/scripts/channel-lib.sh" "$workspace/packaging/scripts/channel-lib.sh"
  cp "$script_source" "$workspace/packaging/scripts/publish-homebrew.sh"
  (
    cd "$workspace" || exit 1
    export PATH="$shims:$PATH"
    export TAG=v0.1.0 GH_TOKEN=test-token
    export SHIM_LOG_DIR="$log"
    export REAL_GIT="$real_git" REMOTE_TAP="$remote" FIXTURE_FORMULA="$formula" GIT_ALLOW_PROTOCOL=file
    [[ $(command -v git) == "$shims/git" ]] || { printf 'git shim did not resolve first\n' >&2; exit 99; }
    [[ $(command -v gh) == "$shims/gh" ]] || { printf 'gh shim did not resolve first\n' >&2; exit 99; }
    bash -x packaging/scripts/publish-homebrew.sh >"$log/stdout" 2>"$log/trace"
  ) || return 1

  local clone_count=0 push_count=0 gh_count=0
  [[ -f "$log/clone-targets" ]] && clone_count=$(wc -l < "$log/clone-targets")
  [[ -f "$log/push-targets" ]] && push_count=$(wc -l < "$log/push-targets")
  [[ -f "$log/gh.log" ]] && gh_count=$(wc -l < "$log/gh.log")
  if [[ $gh_count -ne 1 ]]; then
    printf 'homebrew publish step must download the formula exactly once\n' >&2
    return 1
  fi
  if [[ $clone_count -ne 1 ]]; then
    printf 'homebrew publish step must clone the tap exactly once\n' >&2
    return 1
  fi
  if [[ $push_count -ne 1 ]]; then
    printf 'homebrew publish step must push the tap exactly once\n' >&2
    return 1
  fi

  local target tapdir local_head remote_head
  target=$(cat "$log/clone-targets")
  tapdir="$workspace/$target"
  if [[ $(cat "$log/push-targets") != "$target" ]]; then
    printf 'homebrew publish step must push the cloned tap\n' >&2
    return 1
  fi
  local_head=$(git -C "$tapdir" rev-parse HEAD)
  remote_head=$(git --git-dir="$remote" rev-parse HEAD)
  if [[ $local_head != "$remote_head" ]]; then
    printf 'homebrew publish step must push the formula commit\n' >&2
    return 1
  fi
  if [[ ! -f "$tapdir/Formula/stalelink.rb" ]]; then
    printf 'homebrew publish step did not commit Formula/stalelink.rb\n' >&2
    return 1
  fi
  if ! cmp "$formula" "$tapdir/Formula/stalelink.rb"; then
    printf 'homebrew publish step changed the formula content\n' >&2
    return 1
  fi
  if ! git --git-dir="$remote" show HEAD:Formula/stalelink.rb > "$log/pushed-formula"; then
    printf 'homebrew publish step did not push the formula at HEAD\n' >&2
    return 1
  fi
  if ! cmp "$formula" "$log/pushed-formula"; then
    printf 'homebrew publish step pushed different formula content\n' >&2
    return 1
  fi
  if [[ $(git --git-dir="$remote" log -1 --format=%s HEAD) != 'stalelink 0.1.0' ]]; then
    printf 'homebrew publish step must push the formula as stalelink 0.1.0\n' >&2
    return 1
  fi
  if [[ -n $(git -C "$tapdir" status --porcelain) ]]; then
    printf 'homebrew publish step left the tap worktree dirty\n' >&2
    return 1
  fi
  if ! grep -Fq 'update_homebrew_tap ' "$log/trace"; then
    printf 'homebrew publish step must invoke update_homebrew_tap\n' >&2
    return 1
  fi
}

exercise_homebrew_publish positive "$publish_script"

sed '/channel-lib\.sh/d' "$publish_script" > "$tmp/no-source.sh"
if exercise_homebrew_publish no-source "$tmp/no-source.sh" > "$tmp/no-source-result" 2>&1; then
  printf 'expected Homebrew publish script without channel-lib source to fail\n' >&2
  exit 1
fi
grep -Fq 'update_homebrew_tap: command not found' "$tmp/no-source-log/trace"

sed '/update_homebrew_tap/s/^/# /' "$publish_script" > "$tmp/no-helper.sh"
if exercise_homebrew_publish no-helper "$tmp/no-helper.sh" > "$tmp/no-helper-result" 2>&1; then
  printf 'expected Homebrew publish script without update_homebrew_tap to fail\n' >&2
  exit 1
fi
grep -Fq 'did not commit Formula/stalelink.rb' "$tmp/no-helper-result"

helper_line=$(grep -m1 'update_homebrew_tap' "$publish_script")
awk -v helper="$helper_line" '
  index($0, "update_homebrew_tap") {next}
  /^git[[:space:]]+-C[[:space:]].*[[:space:]]push([[:space:]]|$)/ && !done {print; print helper; done=1; next}
  {print}
' "$publish_script" > "$tmp/wrong-order.sh"
helper_position=$(grep -n 'update_homebrew_tap' "$tmp/wrong-order.sh" | cut -d: -f1)
push_position=$(grep -nE '^git[[:space:]]+-C[[:space:]].*[[:space:]]push([[:space:]]|$)' "$tmp/wrong-order.sh" | cut -d: -f1)
if [[ -z $helper_position || -z $push_position || $helper_position -le $push_position ]]; then
  printf 'wrong-order mutation construction did not move the helper after push\n' >&2
  exit 1
fi
if exercise_homebrew_publish wrong-order "$tmp/wrong-order.sh" > "$tmp/wrong-order-result" 2>&1; then
  printf 'expected Homebrew publish script with push before the helper to fail\n' >&2
  exit 1
fi
grep -Fq 'must push the formula commit' "$tmp/wrong-order-result"

sed -E 's|^git[[:space:]]+-C[[:space:]]+tap[[:space:]]+push([[:space:]]*)$|git -C tap push ssh://example.invalid/homebrew-tap.git HEAD:main|' "$publish_script" > "$tmp/explicit-push.sh"
if exercise_homebrew_publish explicit-push "$tmp/explicit-push.sh" > "$tmp/explicit-push-result" 2>&1; then
  printf 'expected Homebrew publish script with an explicit push destination to fail\n' >&2
  exit 1
fi
grep -Fq 'push must use the cloned origin, not an explicit destination' "$tmp/explicit-push-log/trace"

expect_workflow_failure() {
  local name=$1
  if node "$root/packaging/scripts/test-homebrew-workflow.js" "$tmp/$name.yml" > "$tmp/$name-node.log" 2>&1; then
    printf 'expected publish-homebrew.yml mutation %s to fail\n' "$name" >&2
    exit 1
  fi
  if ! grep -Fq 'exact audited publish-step shape' "$tmp/$name-node.log"; then
    printf 'publish-homebrew.yml mutation %s failed for the wrong reason\n' "$name" >&2
    cat "$tmp/$name-node.log" >&2
    exit 1
  fi
}

awk '{print} /^        with:$/ {print "        # Checkout options"}' "$workflow" > "$tmp/comment-positive.yml"
node "$root/packaging/scripts/test-homebrew-workflow.js" "$tmp/comment-positive.yml"
sed 's|^        run: bash packaging/scripts/publish-homebrew.sh$|        run: "bash packaging/scripts/publish-homebrew.sh"|' "$workflow" > "$tmp/quoted-run-positive.yml"
node "$root/packaging/scripts/test-homebrew-workflow.js" "$tmp/quoted-run-positive.yml"

awk '{print} /persist-credentials: false/ {print "          ref: ${{ inputs.tag }}"}' "$workflow" > "$tmp/wrong-ref.yml"
expect_workflow_failure wrong-ref
awk '
  /- name: Push cargo-dist-generated formula/ {
    print "      - uses: actions/checkout@d23441a48e516b6c34aea4fa41551a30e30af803"
    print "        with:"
    print "          ref: ${{ inputs.tag }}"
  }
  {print}
' "$workflow" > "$tmp/second-checkout.yml"
expect_workflow_failure second-checkout
sed 's|^        run: bash packaging/scripts/publish-homebrew.sh$|        run: echo bypassed|' "$workflow" > "$tmp/wrong-publish-command.yml"
expect_workflow_failure wrong-publish-command
awk '{print} /^        run: bash packaging\/scripts\/publish-homebrew.sh$/ {print "          && git -C tap push"}' "$workflow" > "$tmp/run-continuation.yml"
expect_workflow_failure run-continuation
awk '
  /- name: Push cargo-dist-generated formula/ {
    print "      - {uses: actions/checkout@d23441a48e516b6c34aea4fa41551a30e30af803, with: {ref: \"${{ inputs.tag }}\" }}"
  }
  {print}
' "$workflow" > "$tmp/flow-second-checkout.yml"
expect_workflow_failure flow-second-checkout
awk '
  {print}
  /^        run: bash packaging\/scripts\/publish-homebrew.sh$/ {
    print "  #NOTE:"
    print "      - uses: actions/checkout@d23441a48e516b6c34aea4fa41551a30e30af803"
    print "        with:"
    print "          ref: ${{ inputs.tag }}"
  }
' "$workflow" > "$tmp/comment-hidden-step.yml"
expect_workflow_failure comment-hidden-step
nbsp=$(printf '\302\240')
sed "s%publish-homebrew.sh%publish-homebrew.sh${nbsp}# || echo bypassed%" "$workflow" > "$tmp/nbsp-comment.yml"
expect_workflow_failure nbsp-comment
{
  cat "$workflow"
  printf '      # comment\r      - run: echo bypassed\n'
} > "$tmp/bare-cr-hidden-step.yml"
expect_workflow_failure bare-cr-hidden-step
sed 's|^  publish:$|  "publish":|' "$workflow" | awk '
  {print}
  /^        run: bash packaging\/scripts\/publish-homebrew.sh$/ {print "      - run: echo bypassed"}
' > "$tmp/decoy-publish-steps.yml"
cat >> "$tmp/decoy-publish-steps.yml" <<'YAML'
run-name: '
  publish:
    steps:
      - uses: actions/checkout@d23441a48e516b6c34aea4fa41551a30e30af803
        with:
          persist-credentials: false
      - name: Push cargo-dist-generated formula
        run: bash packaging/scripts/publish-homebrew.sh
  '
YAML
expect_workflow_failure decoy-publish-steps
