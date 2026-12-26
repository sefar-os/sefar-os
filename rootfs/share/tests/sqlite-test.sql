-- SQLite 3 shell on Sefar OS (a Linux program), database file on /tmp.
CREATE TABLE users(id INTEGER PRIMARY KEY, name TEXT NOT NULL, uid INTEGER);
INSERT INTO users(name, uid) VALUES ('root', 0), ('alice', 1000), ('bob', 1001);
CREATE INDEX users_uid ON users(uid);
BEGIN;
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
  INSERT INTO users(name, uid) SELECT 'user' || i, 2000 + i FROM n;
COMMIT;
SELECT 'sqlite: rows ' || count(*) FROM users;
SELECT 'sqlite: alice has uid ' || uid FROM users WHERE name = 'alice';
SELECT 'sqlite: sum ' || sum(uid) FROM users WHERE uid >= 2000;
UPDATE users SET name = 'ALICE' WHERE uid = 1000;
DELETE FROM users WHERE uid > 6000;
SELECT 'sqlite: after delete ' || count(*) || ', ' || (SELECT name FROM users WHERE uid = 1000) FROM users;
PRAGMA integrity_check;
SELECT 'sqlite: version ' || sqlite_version();
