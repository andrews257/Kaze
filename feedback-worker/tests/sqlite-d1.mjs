import fs from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
export const SCHEMA_SQL = fs.readFileSync(
    path.join(__dirname, "..", "migrations", "0001_analytics.sql"),
    "utf8",
);

/**
 * Lightweight Cloudflare D1-compatible adapter backed by real SQLite (`node:sqlite`).
 * Supports `prepare().bind().first()/all()/run()` and atomic `batch()`.
 */
export function createSqliteD1(filePath = ":memory:") {
    const db = new DatabaseSync(filePath);
    db.exec("PRAGMA foreign_keys = ON;");
    db.exec(SCHEMA_SQL);

    function makeStatement(sql, params = []) {
        return {
            _sql: sql,
            _params: params,
            bind(...values) {
                return makeStatement(sql, values);
            },
            async first() {
                const stmt = db.prepare(sql);
                return stmt.get(...params) ?? null;
            },
            async all() {
                const stmt = db.prepare(sql);
                return { results: stmt.all(...params), success: true };
            },
            async run() {
                const stmt = db.prepare(sql);
                const info = stmt.run(...params);
                return {
                    success: true,
                    meta: {
                        changes: Number(info.changes ?? 0),
                        last_row_id: Number(info.lastInsertRowid ?? 0),
                    },
                };
            },
        };
    }

    return {
        rawDb: db,
        prepare(sql) {
            return makeStatement(sql);
        },
        async batch(statements) {
            db.exec("BEGIN IMMEDIATE;");
            try {
                const results = [];
                for (const st of statements) {
                    const info = db.prepare(st._sql).run(...st._params);
                    results.push({
                        success: true,
                        meta: {
                            changes: Number(info.changes ?? 0),
                            last_row_id: Number(info.lastInsertRowid ?? 0),
                        },
                    });
                }
                db.exec("COMMIT;");
                return results;
            } catch (err) {
                db.exec("ROLLBACK;");
                throw err;
            }
        },
    };
}

export function createMemoryKv(initial = {}) {
    const store = new Map(Object.entries(initial));
    return {
        _store: store,
        async get(key) {
            return store.has(key) ? store.get(key) : null;
        },
        async put(key, value) {
            store.set(key, String(value));
        },
        async delete(key) {
            store.delete(key);
        },
    };
}

export function allowAllRateLimit() {
    return {
        async limit() {
            return { success: true };
        },
    };
}
