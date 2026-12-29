#!/bin/sh
# clippy for everything, without what is only a matter of taste. CI runs `./clippy.sh -D warnings`.
cd "$(dirname "$0")" || exit
exec cargo clippy --workspace --keep-going -- \
    -A clippy::type_complexity \
    -A clippy::large_enum_variant \
    -A clippy::result_large_err \
    -A clippy::too_many_arguments \
    -A clippy::wrong_self_convention \
    -A clippy::chunks_exact_to_as_chunks \
    -A clippy::some_filter \
    -A clippy::needless_range_loop \
    -A clippy::redundant_closure_call \
    -A clippy::match_overlapping_arm \
    -A clippy::tabs_in_doc_comments \
    "$@"
