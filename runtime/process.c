/* Process helpers are included only in programs that call them. */
static char* krait_cmd(krait_str cmd) {
    char* p = (char*)krait_malloc((size_t)cmd.len + 1);
    if (!p) krait_no_memory();
    krait_copy(p, cmd.ptr, (size_t)cmd.len);
    p[cmd.len] = 0;
    return p;
}
static krait_string krait_exec(krait_str cmd) {
    char* p = krait_cmd(cmd);
    KRAIT_WAITS();
    FILE* f = popen(p, "r");
    krait_free(p);
    if (!f) return krait_string_new();
    krait_string s = krait_string_new();
    char buf[65536];
    size_t n;
    while ((n = fread(buf, 1, sizeof buf, f)) > 0) s = krait_string_push(s, buf, (int64_t)n);
    pclose(f);
    return s;
}
static int64_t krait_exec_status(krait_str cmd) {
    char* p = krait_cmd(cmd);
    KRAIT_WAITS();
    int rc = system(p);
    krait_free(p);
    /* A signal ended it, which is no status. */
    if (rc == -1 || !WIFEXITED(rc)) return -1;
    return (int64_t)WEXITSTATUS(rc);
}
