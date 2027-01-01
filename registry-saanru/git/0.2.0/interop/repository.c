#include <git2.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Each snapshot keeps one libgit2 initialization until its last Saanru owner drops it. */
typedef struct { git_repository *repo; git_status_list *entries; } kgit_snapshot;
typedef struct { git_buf text; } kgit_patch;

static void kgit_error(char *why, const char *fallback) {
    const git_error *error = git_error_last();
    snprintf(why, 512, "%s", error && error->message ? error->message : fallback);
}

kgit_snapshot *kgit_status(const char *path, char *why) {
    if (git_libgit2_init() < 0) { kgit_error(why, "cannot initialize libgit2"); return NULL; }
    kgit_snapshot *snapshot = calloc(1, sizeof *snapshot);
    git_repository *repo = NULL;
    git_status_options opts;
    if (!snapshot) { snprintf(why, 512, "out of memory"); goto failed; }
    if (git_repository_open_ext(&repo, path, 0, NULL) < 0 ||
        git_status_options_init(&opts, GIT_STATUS_OPTIONS_VERSION) < 0) goto git_failed;
    opts.flags = GIT_STATUS_OPT_INCLUDE_UNTRACKED | GIT_STATUS_OPT_RECURSE_UNTRACKED_DIRS |
                 GIT_STATUS_OPT_SORT_CASE_SENSITIVELY;
    if (git_status_list_new(&snapshot->entries, repo, &opts) < 0) goto git_failed;
    snapshot->repo = repo;
    return snapshot;
git_failed:
    kgit_error(why, "cannot read working tree status");
failed:
    git_repository_free(repo);
    free(snapshot);
    git_libgit2_shutdown();
    return NULL;
}

void kgit_status_free(kgit_snapshot *s) {
    if (s) { git_status_list_free(s->entries); git_repository_free(s->repo); free(s); git_libgit2_shutdown(); }
}
int64_t kgit_count(kgit_snapshot *s) { return (int64_t)git_status_list_entrycount(s->entries); }
const char *kgit_path(kgit_snapshot *s, int64_t i) {
    const git_status_entry *e = git_status_byindex(s->entries, (size_t)i);
    const git_diff_delta *d = e->index_to_workdir ? e->index_to_workdir : e->head_to_index;
    return d->new_file.path ? d->new_file.path : d->old_file.path;
}
int64_t kgit_flags(kgit_snapshot *s, int64_t i) { return git_status_byindex(s->entries, (size_t)i)->status; }

kgit_patch *kgit_diff(const char *path, const char *before, int64_t a, const char *after, int64_t b, char *why) {
    if (git_libgit2_init() < 0) { kgit_error(why, "cannot initialize libgit2"); return NULL; }
    kgit_patch *result = calloc(1, sizeof *result);
    git_patch *patch = NULL;
    if (!result) { snprintf(why, 512, "out of memory"); goto failed; }
    if (git_patch_from_buffers(&patch, before, (size_t)a, path, after, (size_t)b, path, NULL) < 0 ||
        (patch && git_patch_to_buf(&result->text, patch) < 0)) {
        kgit_error(why, "cannot render patch");
        goto failed;
    }
    git_patch_free(patch);
    return result;
failed:
    git_patch_free(patch);
    if (result) { git_buf_dispose(&result->text); free(result); }
    git_libgit2_shutdown();
    return NULL;
}
const char *kgit_patch_text(kgit_patch *p) { return p->text.ptr ? p->text.ptr : ""; }
void kgit_patch_free(kgit_patch *p) {
    if (p) { git_buf_dispose(&p->text); free(p); git_libgit2_shutdown(); }
}
