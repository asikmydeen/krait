/* Process helpers are included only in programs that call them. */
static char* saanru_cmd(saanru_str cmd) {
    char* p = (char*)saanru_malloc((size_t)cmd.len + 1);
    if (!p) saanru_no_memory();
    saanru_copy(p, cmd.ptr, (size_t)cmd.len);
    p[cmd.len] = 0;
    return p;
}
static saanru_string saanru_exec(saanru_str cmd) {
    char* p = saanru_cmd(cmd);
    SAANRU_WAITS();
    FILE* f = popen(p, "r");
    saanru_free(p);
    if (!f) return saanru_string_new();
    saanru_string s = saanru_string_new();
    char buf[65536];
    size_t n;
    while ((n = fread(buf, 1, sizeof buf, f)) > 0) s = saanru_string_push(s, buf, (int64_t)n);
    pclose(f);
    return s;
}
static int64_t saanru_exec_status(saanru_str cmd) {
    char* p = saanru_cmd(cmd);
    SAANRU_WAITS();
    int rc = system(p);
    saanru_free(p);
    /* A signal ended it, which is no status. */
    if (rc == -1 || !WIFEXITED(rc)) return -1;
    return (int64_t)WEXITSTATUS(rc);
}
