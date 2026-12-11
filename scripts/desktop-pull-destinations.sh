#!/usr/bin/env bash
# Desktop Promote's pull bundle destinations (docs/enterprise-distribution.md,
# Pull model): the profile's pull repository release v<version>, its pull
# bucket prefix v<version>/, or both.
#
#   desktop-pull-destinations.sh preflight   check every destination, write nothing
#   desktop-pull-destinations.sh upload-s3   create-only upload of pull/ to the pull bucket
#
# Run in the promote job's work directory, where pull/ holds the bundle: every
# file SHA256SUMS lists, SHA256SUMS, and (for upload-s3)
# SHA256SUMS.sigstore.json. Environment: VERSION; PULL_RELEASES_REPOSITORY
# (owner/name) and GH_TOKEN for the pull repository; PULL_S3_BUCKET and
# PULL_S3_PREFIX (pull/<id>/v<version>/) for the pull bucket; GITHUB_REPOSITORY,
# whose Desktop Promote on main signs every attestation; GITHUB_OUTPUT.
#
# One profile and version is one attested bundle wherever it is served.
# preflight runs before anything is attested or written. It checks both
# destinations and exits 1 if either already holds a v<version> that is not
# this bundle in full: a different SHA256SUMS, a missing or unverifiable
# attestation, a missing, changed or extra file. Otherwise it writes
# github=publish|published and s3=upload|uploaded. "published" and "uploaded"
# mean the complete bundle is already there, so a rerun skips that
# destination. A pull bucket upload interrupted before SHA256SUMS can resume
# only when every object it left is this bundle's file, or an attestation of
# this SHA256SUMS.
#
# upload-s3 writes each object with If-None-Match: *, so S3 refuses to replace
# an object that exists. Every file goes first, then the attestation, then
# SHA256SUMS: an operator who finds SHA256SUMS finds the whole bundle. An
# object that already exists is accepted only when it is the same file, or
# for the attestation, one that verifies for this SHA256SUMS.
set -euo pipefail

SIGNER_REF=refs/heads/main
NAME_RE='^[A-Za-z0-9][A-Za-z0-9._-]*$'

die() {
  echo "::error::$1"
  exit 1
}

# The attestation $1 is of the SHA256SUMS $2, signed by this repository's
# Desktop Promote at main from a run on main (as the operator requires).
attested() {
  gh attestation verify "$2" --bundle "$1" --owner "${GITHUB_REPOSITORY%%/*}" \
    --cert-identity "https://github.com/$GITHUB_REPOSITORY/.github/workflows/desktop-promote.yml@$SIGNER_REF" \
    --source-ref "$SIGNER_REF" > /dev/null 2>&1
}

listed() {
  awk '{ print $2 }' pull/SHA256SUMS
}

# The published bundle in directory $1 ($2 names the destination) is complete
# and is this one: the same SHA256SUMS, an attestation of it that verifies,
# every listed file matching, and nothing else.
same_bundle() {
  local published="$1" where="$2" file name
  if [ ! -f "$published/SHA256SUMS" ] || ! cmp -s "$published/SHA256SUMS" pull/SHA256SUMS; then
    die "$where already holds v$VERSION with a different SHA256SUMS."
  fi
  [ -f "$published/SHA256SUMS.sigstore.json" ] \
    || die "$where holds v$VERSION's SHA256SUMS without its attestation."
  attested "$published/SHA256SUMS.sigstore.json" "$published/SHA256SUMS" \
    || die "$where holds v$VERSION with an attestation that does not verify for its SHA256SUMS."
  (cd "$published" && sha256sum --check --strict --quiet SHA256SUMS > /dev/null 2>&1) \
    || die "$where holds v$VERSION with a listed file missing or not matching SHA256SUMS."
  for file in "$published"/* "$published"/.[!.]*; do
    [ -e "$file" ] || continue
    name="${file##*/}"
    case "$name" in SHA256SUMS|SHA256SUMS.sigstore.json) continue ;; esac
    listed | grep -qxF -- "$name" || die "$where holds v$VERSION with $name, which SHA256SUMS does not list."
  done
}

# An object $1 that an interrupted upload left: this bundle's own file, or an
# attestation of this SHA256SUMS.
resumable() {
  local file="$1" name
  name="$(basename -- "$file")"
  if [ "$name" = SHA256SUMS.sigstore.json ]; then
    attested "$file" pull/SHA256SUMS
  else
    [ "$name" != SHA256SUMS ] && [ -f "pull/$name" ] && cmp -s "$file" "pull/$name"
  fi
}

preflight() {
  local github="" s3="" key name keys file
  [ -f pull/SHA256SUMS ] || die "pull/SHA256SUMS is missing."
  if [ -n "${PULL_RELEASES_REPOSITORY:-}" ]; then
    gh api "repos/$PULL_RELEASES_REPOSITORY/releases?per_page=100" --paginate --slurp \
      | jq --arg tag "v$VERSION" '[add // [] | .[] | select(.tag_name == $tag and .draft == false)] | length' \
      > pull-github-count
    if [ "$(cat pull-github-count)" -gt 0 ]; then
      rm -rf pull-github
      gh release download "v$VERSION" --repo "$PULL_RELEASES_REPOSITORY" --dir pull-github
      same_bundle pull-github "The pull repository"
      echo "::notice::The pull repository already holds this complete bundle as v$VERSION."
      github=published
    else
      github=publish
    fi
  fi
  if [ -n "${PULL_S3_BUCKET:-}" ]; then
    keys="$(aws s3api list-objects-v2 --bucket "$PULL_S3_BUCKET" --prefix "$PULL_S3_PREFIX" --output json \
      | jq -r '.Contents // [] | .[].Key')"
    if [ -z "$keys" ]; then
      s3=upload
    else
      rm -rf pull-s3
      mkdir pull-s3
      while IFS= read -r key; do
        name="${key#"$PULL_S3_PREFIX"}"
        [[ "$name" =~ $NAME_RE ]] || die "The pull bucket holds an unexpected object under v$VERSION/."
        aws s3 cp --only-show-errors "s3://$PULL_S3_BUCKET/$key" "pull-s3/$name"
      done <<< "$keys"
      if [ -f pull-s3/SHA256SUMS ]; then
        same_bundle pull-s3 "The pull bucket"
        echo "::notice::The pull bucket already holds this complete bundle under v$VERSION/."
        s3=uploaded
      else
        for file in pull-s3/*; do
          name="${file##*/}"
          resumable "$file" \
            || die "The pull bucket holds a partial v$VERSION whose $name is not this bundle's."
        done
        echo "::notice::Resuming an interrupted pull bucket upload of v$VERSION."
        s3=upload
      fi
    fi
  fi
  {
    echo "github=$github"
    echo "s3=$s3"
  } >> "$GITHUB_OUTPUT"
}

put() {
  local name="$1"
  if aws s3api put-object --bucket "$PULL_S3_BUCKET" --key "$PULL_S3_PREFIX$name" --body "pull/$name" \
    --if-none-match '*' > /dev/null 2> pull-s3-put.txt; then
    return 0
  fi
  grep -qE 'PreconditionFailed|\(412\)' pull-s3-put.txt || {
    cat pull-s3-put.txt >&2
    die "Uploading $name to the pull bucket failed."
  }
  # It exists already (a resumed upload, or a concurrent run): never replaced.
  rm -f pull-s3-existing
  aws s3 cp --only-show-errors "s3://$PULL_S3_BUCKET/$PULL_S3_PREFIX$name" pull-s3-existing
  if [ "$name" = SHA256SUMS.sigstore.json ]; then
    attested pull-s3-existing pull/SHA256SUMS \
      || die "The pull bucket already holds an attestation for v$VERSION that is not of this SHA256SUMS."
  else
    cmp -s pull-s3-existing "pull/$name" || die "The pull bucket already holds a different $name for v$VERSION."
  fi
  echo "::notice::The pull bucket already holds this $name for v$VERSION."
}

upload_s3() {
  local file name
  for name in SHA256SUMS SHA256SUMS.sigstore.json; do
    [ -f "pull/$name" ] || die "pull/$name is missing."
  done
  for file in pull/*; do
    name="${file#pull/}"
    case "$name" in SHA256SUMS|SHA256SUMS.sigstore.json) continue ;; esac
    [[ "$name" =~ $NAME_RE ]] || die "pull/ holds $name, which is not a bare file name."
    put "$name"
  done
  put SHA256SUMS.sigstore.json
  put SHA256SUMS
}

case "${1:-}" in
  preflight) preflight ;;
  upload-s3) upload_s3 ;;
  *)
    echo "usage: desktop-pull-destinations.sh preflight|upload-s3" >&2
    exit 2
    ;;
esac
