/* The parent alone reads or records a passing verdict. A missing or partial record
   costs a test execution. A project can remove its cache at any time. */
static int krait_test_hit(const char *path) {
    if (!path) return 0;
    FILE *record = fopen(path, "rb");
    if (!record) return 0;
    const char *key = strrchr(path, '/') + 1;
    char data[65];
    size_t n = fread(data, 1, sizeof data, record);
    int hit = !ferror(record) && n == 64 && memcmp(key, data, 64) == 0;
    fclose(record);
    return hit;
}
static void krait_test_save(const char *path) {
    if (!path) return;
    size_t n = strlen(path);
    char *tmp = malloc(n + 32);
    if (!tmp) return;
    snprintf(tmp, n + 32, "%s.%ld.tmp", path, (long)getpid());
    FILE *record = fopen(tmp, "wbx");
    if (record) {
        size_t written = fwrite(strrchr(path, '/') + 1, 1, 64, record);
        if (fclose(record) == 0 && written == 64) rename(tmp, path);
        unlink(tmp);
    }
    free(tmp);
}
