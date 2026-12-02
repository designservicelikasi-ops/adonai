-- Rollback of 0009_tick_first.sql. Engine stopped, after a backup:
--   sqlite3 data/aegis.db < crates/aegis-data/migrations_down/0009_tick_first.down.sql
DROP INDEX IF EXISTS idx_news_items_cluster;
DROP INDEX IF EXISTS idx_news_items_time;
DROP TABLE IF EXISTS news_items;
DROP INDEX IF EXISTS idx_experiences_strategy;
DROP INDEX IF EXISTS idx_experiences_ts;
DROP TABLE IF EXISTS experiences;
DELETE FROM _sqlx_migrations WHERE version = 9;
