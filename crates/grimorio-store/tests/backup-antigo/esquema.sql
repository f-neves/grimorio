-- O esquema do aplicativo antigo, uma parte por versão, como as migrações dele o deixam.
-- A data das migrações é fixa.
-- versão 0
CREATE TABLE IF NOT EXISTS decks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  format TEXT,
  notes TEXT,
  created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS deck_cards (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  deck_id INTEGER NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  scryfall_id TEXT,
  quantity INTEGER NOT NULL DEFAULT 1,
  sideboard INTEGER NOT NULL DEFAULT 0
);

-- versão 1
ALTER TABLE deck_cards ADD COLUMN image_uri TEXT;
ALTER TABLE deck_cards ADD COLUMN set_code TEXT;

-- versão 2
ALTER TABLE deck_cards ADD COLUMN english_name TEXT;

-- versão 3
ALTER TABLE deck_cards ADD COLUMN image_local TEXT;

-- versão 4
ALTER TABLE decks ADD COLUMN cover_uri TEXT;
ALTER TABLE deck_cards ADD COLUMN mana_value INTEGER;

-- versão 5
ALTER TABLE deck_cards ADD COLUMN type_line TEXT;
ALTER TABLE deck_cards ADD COLUMN colors TEXT;

-- versão 6
ALTER TABLE deck_cards ADD COLUMN zone TEXT NOT NULL DEFAULT 'main';
UPDATE deck_cards SET zone = CASE WHEN sideboard = 1 THEN 'side' ELSE 'main' END;

-- versão 7
ALTER TABLE deck_cards ADD COLUMN token_ids TEXT;
CREATE TABLE IF NOT EXISTS tokens (
  id TEXT PRIMARY KEY,
  oracle_id TEXT,
  name TEXT NOT NULL,
  type_line TEXT,
  pt TEXT,
  colors TEXT,
  image_uri TEXT,
  image_local TEXT
);
CREATE TABLE IF NOT EXISTS card_rulings (
  card_id TEXT NOT NULL,
  seq INTEGER NOT NULL,
  published_at TEXT,
  comment TEXT NOT NULL,
  source TEXT
);
CREATE TABLE IF NOT EXISTS card_rulings_fetched (
  card_id TEXT PRIMARY KEY,
  fetched_at INTEGER NOT NULL
);

-- versão 8
ALTER TABLE deck_cards ADD COLUMN tags TEXT;

-- versão 9
CREATE TABLE IF NOT EXISTS collection (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  english_name TEXT,
  match_key TEXT NOT NULL UNIQUE,
  scryfall_id TEXT,
  image_uri TEXT,
  image_local TEXT,
  set_code TEXT,
  quantity INTEGER NOT NULL DEFAULT 1
);

-- versão 10
ALTER TABLE deck_cards ADD COLUMN tags_src TEXT;

-- versão 11
CREATE TABLE IF NOT EXISTS custom_tags (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  key TEXT NOT NULL UNIQUE,
  label TEXT NOT NULL,
  color TEXT NOT NULL
);

-- versão 12
ALTER TABLE deck_cards ADD COLUMN image_back_uri TEXT;
ALTER TABLE deck_cards ADD COLUMN image_back_local TEXT;
ALTER TABLE deck_cards ADD COLUMN layout TEXT;

-- versão 13
CREATE TABLE IF NOT EXISTS app_settings (
  key TEXT PRIMARY KEY,
  value TEXT
);

-- versão 14
CREATE TABLE collection_new (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  english_name TEXT,
  match_key TEXT NOT NULL,
  scryfall_id TEXT,
  image_uri TEXT,
  image_local TEXT,
  set_code TEXT,
  collector_number TEXT,
  finish TEXT NOT NULL DEFAULT 'nonfoil',
  condition TEXT NOT NULL DEFAULT 'NM',
  edition_status TEXT NOT NULL DEFAULT 'defined',
  quantity INTEGER NOT NULL DEFAULT 1
);
INSERT INTO collection_new
  (id, name, english_name, match_key, scryfall_id, image_uri, image_local, set_code, quantity, edition_status)
  SELECT id, name, english_name, match_key, scryfall_id, image_uri, image_local, set_code, quantity, 'pending'
  FROM collection;
DROP TABLE collection;
ALTER TABLE collection_new RENAME TO collection;
CREATE UNIQUE INDEX collection_print_uniq
  ON collection (match_key, IFNULL(set_code, ''), IFNULL(collector_number, ''), finish);

-- versão 15
CREATE TABLE IF NOT EXISTS prices (
  key TEXT PRIMARY KEY,
  scryfall_id TEXT,
  match_key TEXT,
  finish TEXT NOT NULL DEFAULT 'nonfoil',
  brl REAL,
  brl_avg REAL,
  usd REAL,
  fx REAL,
  updated_at INTEGER,
  stale INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS prices_match ON prices (match_key);

-- versão 16
ALTER TABLE collection ADD COLUMN location TEXT;

-- versão 17
CREATE TABLE IF NOT EXISTS watchlist (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  english_name TEXT,
  match_key TEXT NOT NULL,
  scryfall_id TEXT,
  image_uri TEXT,
  image_local TEXT,
  set_code TEXT,
  collector_number TEXT,
  finish TEXT NOT NULL DEFAULT 'nonfoil',
  target_brl REAL,
  last_notified_brl REAL,
  created_at INTEGER NOT NULL
);

-- versão 18
CREATE TABLE IF NOT EXISTS value_history (
  day TEXT PRIMARY KEY,
  total_brl REAL,
  total_usd REAL,
  recorded_at INTEGER NOT NULL
);

-- versão 19
CREATE TABLE IF NOT EXISTS locations (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL UNIQUE,
  created_at INTEGER NOT NULL
);
ALTER TABLE collection ADD COLUMN location_id INTEGER;
INSERT OR IGNORE INTO locations (name, created_at)
  SELECT DISTINCT TRIM(location), 1700000000000 FROM collection
  WHERE location IS NOT NULL AND TRIM(location) <> '';
UPDATE collection SET location_id = (
  SELECT id FROM locations WHERE locations.name = TRIM(collection.location)
) WHERE location IS NOT NULL AND TRIM(location) <> '';
DROP INDEX IF EXISTS collection_print_uniq;
CREATE UNIQUE INDEX collection_print_uniq
  ON collection (match_key, IFNULL(set_code, ''), IFNULL(collector_number, ''), finish, IFNULL(location_id, 0));

-- versão 20
ALTER TABLE collection ADD COLUMN proxy INTEGER NOT NULL DEFAULT 0;
DROP INDEX IF EXISTS collection_print_uniq;
CREATE UNIQUE INDEX collection_print_uniq
  ON collection (match_key, IFNULL(set_code, ''), IFNULL(collector_number, ''), finish, IFNULL(location_id, 0), proxy);

-- versão 21
ALTER TABLE collection ADD COLUMN type_line TEXT;
ALTER TABLE collection ADD COLUMN mana_value REAL;
ALTER TABLE collection ADD COLUMN colors TEXT;
ALTER TABLE collection ADD COLUMN tags TEXT;
ALTER TABLE collection ADD COLUMN tags_src TEXT;
ALTER TABLE locations ADD COLUMN cover_uri TEXT;

-- versão 22
ALTER TABLE deck_cards ADD COLUMN color_identity TEXT;
ALTER TABLE collection ADD COLUMN color_identity TEXT;

-- versão 23
ALTER TABLE collection ADD COLUMN for_trade INTEGER NOT NULL DEFAULT 0;

-- versão 24
CREATE TABLE IF NOT EXISTS card_index (
  oracle_id TEXT PRIMARY KEY,
  english_name TEXT NOT NULL,
  scryfall_id TEXT,
  lang TEXT,
  set_code TEXT,
  set_name TEXT,
  collector_number TEXT,
  image_uri TEXT,
  back_image_uri TEXT,
  mana_value REAL,
  type_line TEXT,
  oracle_text TEXT,
  colors TEXT,
  color_identity TEXT,
  layout TEXT,
  finishes TEXT,
  source TEXT NOT NULL DEFAULT 'learned',
  updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS card_names (
  name_norm TEXT NOT NULL,
  lang TEXT NOT NULL,
  oracle_id TEXT NOT NULL,
  name_display TEXT NOT NULL,
  source TEXT NOT NULL DEFAULT 'learned',
  PRIMARY KEY (name_norm, lang, oracle_id)
);
CREATE INDEX IF NOT EXISTS card_names_norm ON card_names (name_norm);

-- versão 25
ALTER TABLE deck_cards ADD COLUMN added_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE collection ADD COLUMN added_at INTEGER NOT NULL DEFAULT 0;
UPDATE deck_cards SET added_at = 1700000000000;
UPDATE collection SET added_at = 1700000000000;
CREATE TRIGGER IF NOT EXISTS deck_cards_added_at AFTER INSERT ON deck_cards
  WHEN NEW.added_at = 0
  BEGIN UPDATE deck_cards SET added_at = CAST(strftime('%s','now') AS INTEGER) * 1000 WHERE rowid = NEW.rowid; END;
CREATE TRIGGER IF NOT EXISTS collection_added_at AFTER INSERT ON collection
  WHEN NEW.added_at = 0
  BEGIN UPDATE collection SET added_at = CAST(strftime('%s','now') AS INTEGER) * 1000 WHERE rowid = NEW.rowid; END;

-- versão 26
ALTER TABLE deck_cards ADD COLUMN pt_name TEXT;
ALTER TABLE deck_cards ADD COLUMN names_done INTEGER NOT NULL DEFAULT 0;
ALTER TABLE collection ADD COLUMN pt_name TEXT;
ALTER TABLE collection ADD COLUMN names_done INTEGER NOT NULL DEFAULT 0;

-- versão 27
ALTER TABLE deck_cards ADD COLUMN proxy INTEGER NOT NULL DEFAULT 0;
ALTER TABLE decks ADD COLUMN virtual INTEGER NOT NULL DEFAULT 0;
CREATE TABLE IF NOT EXISTS missing_manual (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  english_name TEXT,
  scryfall_id TEXT,
  image_uri TEXT,
  quantity INTEGER NOT NULL DEFAULT 1,
  added_at INTEGER NOT NULL DEFAULT 0
);
CREATE TRIGGER IF NOT EXISTS missing_manual_added_at AFTER INSERT ON missing_manual
  WHEN NEW.added_at = 0
  BEGIN UPDATE missing_manual SET added_at = CAST(strftime('%s','now') AS INTEGER) * 1000 WHERE rowid = NEW.rowid; END;

-- versão 28
CREATE TABLE IF NOT EXISTS multi_deck (
  match_key TEXT PRIMARY KEY,
  real_qty INTEGER NOT NULL DEFAULT 1
);

-- versão 29
ALTER TABLE decks ADD COLUMN sort_order INTEGER;
ALTER TABLE locations ADD COLUMN sort_order INTEGER;
UPDATE decks SET sort_order =
  (SELECT count(*) FROM decks other WHERE other.created_at > decks.created_at);
UPDATE locations SET sort_order =
  (SELECT count(*) FROM locations other WHERE other.name COLLATE NOCASE < locations.name);

-- versão 30
ALTER TABLE deck_cards ADD COLUMN collector_number TEXT;

-- versão 31
CREATE TABLE IF NOT EXISTS printings (
  set_code TEXT NOT NULL,
  number TEXT NOT NULL,
  oracle_id TEXT,
  english_name TEXT NOT NULL,
  scryfall_id TEXT,
  langs TEXT,
  finishes TEXT,
  border TEXT,
  frame TEXT,
  effects TEXT,
  rarity TEXT,
  year INTEGER,
  PRIMARY KEY (set_code, number)
);
CREATE INDEX IF NOT EXISTS printings_number ON printings (number);
CREATE INDEX IF NOT EXISTS printings_oracle ON printings (oracle_id);
CREATE TABLE IF NOT EXISTS printing_sets (
  set_code TEXT PRIMARY KEY,
  printed_size INTEGER,
  set_name TEXT,
  released TEXT
);
