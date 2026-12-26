// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

/* SQLite 3 (public domain) built on Sefar's C library (C1.3): create a
 * database file, a table and an index, write in a transaction, query. */
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include "sqlite3.h"

static int fails;
static void check(int ok, const char *what) {
    printf("[c-sqlite] %s: %s\n", ok ? "ok" : "FAILED", what);
    if (!ok) fails++;
}

static int exec(sqlite3 *db, const char *sql) {
    char *err = 0;
    int rc = sqlite3_exec(db, sql, 0, 0, &err);
    if (rc != SQLITE_OK) { printf("[c-sqlite] error: %s\n", err ? err : "?"); sqlite3_free(err); }
    return rc == SQLITE_OK;
}

int main(void) {
    const char *path = "/tmp/c-sqlite.db";
    unlink(path);
    sqlite3 *db;
    check(sqlite3_open(path, &db) == SQLITE_OK, "open a database file");
    check(exec(db, "CREATE TABLE people(id INTEGER PRIMARY KEY, name TEXT, age INT);"
                   "CREATE INDEX by_age ON people(age);"), "create table and index");
    int ok = exec(db, "BEGIN");
    sqlite3_stmt *ins;
    ok = ok && sqlite3_prepare_v2(db, "INSERT INTO people(name, age) VALUES(?, ?)", -1, &ins, 0) == SQLITE_OK;
    for (int i = 0; ok && i < 1000; i++) {
        char name[32];
        snprintf(name, sizeof name, "person %d", i);
        sqlite3_bind_text(ins, 1, name, -1, SQLITE_TRANSIENT);
        sqlite3_bind_int(ins, 2, i % 90);
        ok = sqlite3_step(ins) == SQLITE_DONE;
        sqlite3_reset(ins);
    }
    sqlite3_finalize(ins);
    check(ok && exec(db, "COMMIT"), "insert 1000 rows in a transaction");
    sqlite3_close(db);

    check(sqlite3_open(path, &db) == SQLITE_OK, "open it again");
    sqlite3_stmt *q;
    sqlite3_prepare_v2(db, "SELECT count(*), sum(age), max(name) FROM people WHERE age >= 45", -1, &q, 0);
    int row = sqlite3_step(q) == SQLITE_ROW;
    int n = sqlite3_column_int(q, 0);
    long sum = sqlite3_column_int64(q, 1);
    char best[32] = {0};
    if (row) strncpy(best, (const char *)sqlite3_column_text(q, 2), sizeof best - 1);
    sqlite3_finalize(q);
    printf("[c-sqlite] count=%d sum=%ld max=%s\n", n, sum, best);
    check(row && n == 495 && sum == 33165 && strcmp(best, "person 989") == 0, "query with the index");
    check(exec(db, "PRAGMA integrity_check"), "integrity check");
    sqlite3_close(db);
    printf("[c-sqlite] sqlite %s\n", sqlite3_libversion());
    printf("[c-sqlite] %d failed\n", fails);
    return fails;
}
