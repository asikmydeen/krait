/* The parent alone reads or records a passing verdict. A missing or partial record
   costs a test execution. A project can remove its cache at any time.
   The name of a record is the key of the test. In tests that are linked with other files it also has what `saanru`
   says of these, which is known only after the link. Without that, nothing is reused. */
static char saanru_test_with[65];
static void saanru_test_linked_with(void) {
    const char *with = getenv("SAANRU_TEST_LINKED");
    if (SAANRU_TEST_LINKED && with && strlen(with) == 64) memcpy(saanru_test_with, with, 65);
    unsetenv("SAANRU_TEST_LINKED");
}
/* What the record at `path` has in it; NULL if there can be none. */
static const char *saanru_test_key(const char *path, char key[129]) {
    if (!path || (SAANRU_TEST_LINKED && !*saanru_test_with)) return NULL;
    snprintf(key, 129, "%s%s", strrchr(path, '/') + 1, saanru_test_with);
    return key;
}
static int saanru_test_hit(const char *path) {
    char have[130], room[129];
    const char *key = saanru_test_key(path, room);
    FILE *record = key ? fopen(path, "rb") : NULL;
    if (!record) return 0;
    size_t n = fread(have, 1, sizeof have, record);
    int hit = !ferror(record) && n == strlen(key) && memcmp(key, have, n) == 0;
    fclose(record);
    return hit;
}
static void saanru_test_save(const char *path) {
    char room[129];
    const char *key = saanru_test_key(path, room);
    if (!key) return;
    size_t n = strlen(path);
    char *tmp = malloc(n + 32);
    if (!tmp) return;
    snprintf(tmp, n + 32, "%s.%ld.tmp", path, (long)getpid());
    FILE *record = fopen(tmp, "wbx");
    if (record) {
        size_t written = fwrite(key, 1, strlen(key), record);
        if (fclose(record) == 0 && written == strlen(key)) rename(tmp, path);
        unlink(tmp);
    }
    free(tmp);
}
