#!/usr/bin/env bash
set -euo pipefail

test_dir=$(mktemp -d)
trap 'rm -rf -- "$test_dir"' EXIT
export test_dir

gh() {
    case "$1 $2" in
        'pr list')
            printf '%s\n' '[{"number":42,"title":"update","reviews":[],"headRepositoryOwner":{"login":"example"},"headRefName":"dependabot/cargo/example"}]'
            ;;
        'pr view')
            case "$*" in
                *'--json files'*) printf '%s\n' '{"files":[{"path":"Cargo.lock"}]}' ;;
                *'--json statusCheckRollup,state'*)
                    if [[ "$scenario" == pending ]]; then
                        printf '%s\n' '{"statusCheckRollup":[{"name":"build","status":"IN_PROGRESS","conclusion":null}],"state":"OPEN"}'
                    else
                        printf '%s\n' '{"statusCheckRollup":[],"state":"OPEN"}'
                    fi
                    ;;
                *'--json commits'*) printf '%s\n' '{"commits":[{"authors":[{"login":"dependabot[bot]"}]}]}' ;;
                *'--json mergeStateStatus'*)
                    count=$(<"$test_dir/count")
                    count=$((count + 1))
                    printf '%s\n' "$count" > "$test_dir/count"
                    case "$scenario:$count" in
                        unknown-clean:1|unknown-clean:2|unknown-clean:3|unknown-exhausted:*|pending:1) printf '%s\n' UNKNOWN ;;
                        unknown-clean:4) printf '%s\n' CLEAN ;;
                        dirty:1) printf '%s\n' DIRTY ;;
                        behind:1|blocked:1) printf '%s\n' CLEAN ;;
                        behind:2) printf '%s\n' BEHIND ;;
                        blocked:2) printf '%s\n' BLOCKED ;;
                        *) printf '%s\n' "unexpected status request: $scenario:$count" >&2; return 1 ;;
                    esac
                    ;;
                *) printf '%s\n' "unexpected view: $*" >&2; return 1 ;;
            esac
            ;;
        'pr review'|'pr merge') printf '%s\n' "$*" >> "$test_dir/actions" ;;
        *) printf '%s\n' "unexpected gh: $*" >&2; return 1 ;;
    esac
}

sleep() {
    [[ "$*" == 5 ]]
    printf '%s\n' "$*" >> "$test_dir/sleeps"
}
export -f gh sleep

run_case() {
    export scenario="$1"
    printf '0\n' > "$test_dir/count"
    : > "$test_dir/actions"
    : > "$test_dir/sleeps"
    bash dev/auto-approve-dependabot.sh example/repo > "$test_dir/output"
}

assert_no_action() {
    if grep -q "$1" "$test_dir/actions"; then
        printf 'Unexpected action matching: %s\n' "$1" >&2
        return 1
    fi
}

run_case unknown-clean
[[ $(<"$test_dir/count") == 4 ]]
[[ $(wc -l < "$test_dir/sleeps") == 2 ]]
grep -q '^pr review .*--approve' "$test_dir/actions"
grep -q '^pr merge .*--squash' "$test_dir/actions"
assert_no_action '^pr merge .*--auto'

run_case unknown-exhausted
[[ $(<"$test_dir/count") == 7 ]]
[[ $(wc -l < "$test_dir/sleeps") == 5 ]]
grep -q 'remained UNKNOWN after 6 attempts' "$test_dir/output"
grep -q '^pr review .*--approve' "$test_dir/actions"
assert_no_action '^pr merge '

run_case behind
[[ $(<"$test_dir/count") == 2 ]]
[[ ! -s "$test_dir/sleeps" ]]
grep -q '^pr merge .*--auto --squash' "$test_dir/actions"

run_case blocked
[[ $(<"$test_dir/count") == 2 ]]
[[ ! -s "$test_dir/sleeps" ]]
grep -q '^pr review .*--approve' "$test_dir/actions"
assert_no_action '^pr merge '

run_case dirty
[[ $(<"$test_dir/count") == 1 ]]
[[ ! -s "$test_dir/actions" ]]
[[ ! -s "$test_dir/sleeps" ]]

run_case pending
[[ $(<"$test_dir/count") == 1 ]]
[[ ! -s "$test_dir/sleeps" ]]
grep -q '^pr review .*--approve' "$test_dir/actions"
grep -q '^pr merge .*--auto --squash' "$test_dir/actions"

printf '%s\n' 'Dependabot auto-approval retry tests passed.'