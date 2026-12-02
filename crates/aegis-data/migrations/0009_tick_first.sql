-- v3.0 (AEGIS 3.0, tick-first): experience memory of the Fast Learning engine and
-- news intelligence items. Each experience is one closed trade (or backtest trade) with the
-- tick features at its decision, kept to rebuild the learning models after a restart.
-- Rollback: migrations_down/0009_tick_first.down.sql
CREATE TABLE experiences (
    id TEXT PRIMARY KEY,
    ts_ms INTEGER NOT NULL,
    symbol TEXT NOT NULL,
    strategy_id TEXT NOT NULL,
    origin TEXT NOT NULL,
    data_origin TEXT NOT NULL,
    net REAL NOT NULL,
    payload TEXT NOT NULL
);
CREATE INDEX idx_experiences_ts ON experiences (data_origin, ts_ms);
CREATE INDEX idx_experiences_strategy ON experiences (strategy_id, ts_ms);

CREATE TABLE news_items (
    id TEXT PRIMARY KEY,
    cluster_id TEXT NOT NULL,
    published_ms INTEGER NOT NULL,
    collected_ms INTEGER NOT NULL,
    source TEXT NOT NULL,
    category TEXT NOT NULL,
    importance REAL NOT NULL,
    payload TEXT NOT NULL
);
CREATE INDEX idx_news_items_time ON news_items (published_ms);
CREATE INDEX idx_news_items_cluster ON news_items (cluster_id);
