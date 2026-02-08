#!/usr/bin/env bash
set -euo pipefail

# This script centralizes all container image tag resolution logic that was
# previously split across multiple .gitlab-ci.yml templates.
#
# This is where you will find the answer to why a specific image tag is pulled
# in your job, why did (or did not) we build/push an image, and which pipeline
# context triggered this path.
#
# This is done by setting these variables, which then are used in the .gitlab-ci.yml:
# IMAGE_TAG      (which container tag all jobs should pull)
# IMAGE_REF      (fully-qualified container image reference)
# SHOULD_BUILD   (whether we should build a container image in this pipeline)
# SHOULD_PUSH    (whether a built container image should be pushed to the registry)
#
# The environment file that is consumed by jobs to set the above variables
OUT='image.env'

# Fall back to :main by default
DEFAULT_IMAGE_TAG="${DEFAULT_IMAGE_TAG:-main}"

die() {
  echo "ERROR: $*" >&2
  exit 1
}

# Strict computation of "did Containerfile change?"
# Only call this in contexts where old YAML used `rules:changes ["Containerfile"]`.
containerfile_changed_strict() {
  [[ -n "${CI_COMMIT_SHA:-}" ]] || die "CI_COMMIT_SHA is not set"

  local base_sha=""
  if [[ "${CI_PIPELINE_SOURCE:-}" == "merge_request_event" && -n "${CI_MERGE_REQUEST_DIFF_BASE_SHA:-}" ]]; then
    base_sha="$CI_MERGE_REQUEST_DIFF_BASE_SHA"
  elif [[ -n "${CI_COMMIT_BEFORE_SHA:-}" && "${CI_COMMIT_BEFORE_SHA:-}" != "0000000000000000000000000000000000000000" ]]; then
    base_sha="$CI_COMMIT_BEFORE_SHA"
  fi

  [[ -n "$base_sha" ]] || die "Cannot determine diff base SHA (no MR base and no CI_COMMIT_BEFORE_SHA). Refusing to guess in strict mode."

  # Ensure both commits exist locally. Shallow clones often lack the base SHA.
  if ! git cat-file -e "$base_sha^{commit}" 2>/dev/null; then
    echo "Base commit $base_sha not present locally; attempting to fetch it..."
    git fetch --no-tags origin "$base_sha" || die "Failed to fetch base commit $base_sha"
  fi

  git cat-file -e "$base_sha^{commit}" 2>/dev/null || die "Base commit $base_sha still not present after fetch"
  git cat-file -e "${CI_COMMIT_SHA}^{commit}" 2>/dev/null || die "Head commit $CI_COMMIT_SHA not present locally"

  if git diff --name-only "$base_sha" "$CI_COMMIT_SHA" -- Containerfile | grep -q '^Containerfile$'; then
    echo "true"
  else
    echo "false"
  fi
}

# Default values
containerfile_changed="unknown"
image_tag="$DEFAULT_IMAGE_TAG"
image_tag_reason="fallback-main"
should_build="false"
should_push="false"

# Policies

# In the case where a git tag was done, we want to build and push `:$CI_COMMIT_TAG`
if [[ -n "${CI_COMMIT_TAG:-}" ]]; then
  image_tag="$CI_COMMIT_TAG"
  image_tag_reason="tag"
  should_build="true"
  should_push="true"
  containerfile_changed="n/a"

# If this is a pipeline on the default branch (main), and the Containerfile
# changed then build and push `:main`. If it did not change, then pull `:main`.
elif [[ "${CI_COMMIT_BRANCH:-}" == "${CI_DEFAULT_BRANCH:-}" ]]; then
  containerfile_changed="$(containerfile_changed_strict)"
  image_tag="main"
  image_tag_reason="main-branch"

  if [[ "$containerfile_changed" == "true" ]]; then
    should_build="true"
    should_push="true"
  fi

# If this is a merge request in the target project (tpo), then we will have a
# merged-result pipeline. If Containerfile changed, build/push `:mr-$CI_COMMIT_REF_SLUG`.
# If it didn't change, pull `:main`.
elif [[ "${CI_PIPELINE_SOURCE:-}" == "merge_request_event" && "${CI_PROJECT_ROOT_NAMESPACE:-}" == "tpo" ]]; then
  containerfile_changed="$(containerfile_changed_strict)"
  if [[ "$containerfile_changed" == "true" ]]; then
    image_tag="mr-${CI_COMMIT_REF_SLUG}"
    image_tag_reason="mr-merged-result-target-with-change"
    should_build="true"
    should_push="true"
  else
    image_tag="main"
    image_tag_reason="mr-target-no-containerfile-change"
  fi

# If this is a branch pipeline in the main project, and the Containerfile
# changed, then build/push `:$CI_COMMIT_REF_SLUG`. If it didn't change, pull `:main`.
elif [[ -n "${CI_COMMIT_BRANCH:-}" && "${CI_PROJECT_ROOT_NAMESPACE:-}" == "tpo" ]]; then
  containerfile_changed="$(containerfile_changed_strict)"
  if [[ "$containerfile_changed" == "true" ]]; then
    image_tag="${CI_COMMIT_REF_SLUG}"
    image_tag_reason="branch-in-main-project-with-change"
    should_build="true"
    should_push="true"
  else
    image_tag="main"
    image_tag_reason="branch-in-main-project-no-containerfile-change"
  fi

# If this is a merge request in a fork, and Containerfile changed, build/push
# `:$CI_COMMIT_REF_SLUG` into the fork's registry. If it didn't change, pull `:main`.
elif [[ "${CI_PIPELINE_SOURCE:-}" == "merge_request_event" && "${CI_PROJECT_NAMESPACE:-}" != "tpo" ]]; then
  containerfile_changed="$(containerfile_changed_strict)"
  if [[ "$containerfile_changed" == "true" ]]; then
    image_tag="${CI_COMMIT_REF_SLUG}"
    image_tag_reason="mr-in-fork-with-change"
    should_build="true"
    should_push="true"
  else
    image_tag="main"
    image_tag_reason="mr-in-fork-no-containerfile-change"
  fi
else
  # Everything else: fall back to main image, no build/push.
  containerfile_changed="unknown"
fi

# Determine where to pull the image from:
# - In forks, fallback :main should come from the canonical project registry.
# - When we are building/pushing (e.g., fork Containerfile change), we use the fork registry.
image_repo="${CI_REGISTRY_IMAGE}"

if [[ "${CI_PROJECT_NAMESPACE:-}" != "tpo" ]]; then
  # Fork context
  if [[ "${should_build}" != "true" && "${image_tag}" == "main" ]]; then
    [[ -n "${CANONICAL_IMAGE_REPO:-}" ]] || die "CANONICAL_IMAGE_REPO is not set (required for fork fallback to :main)"
    image_repo="${CANONICAL_IMAGE_REPO}"
  fi
fi

# Set the final image reference
image_ref="${image_repo}:${image_tag}"

# Output information into the job log, to aid debugging
ctx_pipeline_source="${CI_PIPELINE_SOURCE:-}"
ctx_is_mr="false"; [[ "${CI_PIPELINE_SOURCE:-}" == "merge_request_event" ]] && ctx_is_mr="true"
ctx_is_tag="false"; [[ -n "${CI_COMMIT_TAG:-}" ]] && ctx_is_tag="true"
ctx_is_branch="false"; [[ -n "${CI_COMMIT_BRANCH:-}" ]] && ctx_is_branch="true"
ctx_is_default_branch="false"; [[ -n "${CI_COMMIT_BRANCH:-}" && "${CI_COMMIT_BRANCH:-}" == "${CI_DEFAULT_BRANCH:-}" ]] && ctx_is_default_branch="true"
ctx_is_tpo_root="false"; [[ "${CI_PROJECT_ROOT_NAMESPACE:-}" == "tpo" ]] && ctx_is_tpo_root="true"
ctx_is_fork="false"; [[ -n "${CI_PROJECT_NAMESPACE:-}" && "${CI_PROJECT_NAMESPACE:-}" != "tpo" ]] && ctx_is_fork="true"

echo "---- resolved image context information ----"
echo "project_path=${CI_PROJECT_PATH:-}"
echo "project_namespace=${CI_PROJECT_NAMESPACE:-} root_namespace=${CI_PROJECT_ROOT_NAMESPACE:-}"
echo "pipeline_source=${ctx_pipeline_source} is_mr=${ctx_is_mr} is_tag=${ctx_is_tag}"
echo "commit_branch=${CI_COMMIT_BRANCH:-} default_branch=${CI_DEFAULT_BRANCH:-} is_default_branch=${ctx_is_default_branch}"
echo "commit_tag=${CI_COMMIT_TAG:-} ref_slug=${CI_COMMIT_REF_SLUG:-}"
echo "is_fork=${ctx_is_fork} is_tpo_root=${ctx_is_tpo_root}"
echo "containerfile_changed=${containerfile_changed}"
echo "Using image_repo=${image_repo} image_tag=${image_tag} => IMAGE_REF=${image_ref}"
echo "decision: image_tag=${image_tag} reason=${image_tag_reason} should_build=${should_build} should_push=${should_push}"
echo "--------------------------------"

# Emit the values into the environment file, to be consumed by the gitlab CI jobs
{
  echo "IMAGE_TAG=$image_tag"
  echo "IMAGE_REF=$image_ref"
  echo "IMAGE_TAG_REASON=$image_tag_reason"
  echo "CONTAINERFILE_CHANGED=$containerfile_changed"
  echo "SHOULD_BUILD=$should_build"
  echo "SHOULD_PUSH=$should_push"
} > "$OUT"

echo "Resolved image configuration:"
cat "$OUT"
