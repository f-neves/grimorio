-- Esquema 1 (ADR 0008).
--
-- Toda tabela do usuário tem as colunas da sincronização:
--   id          uuid criado no aparelho
--   rev         última versão vinda do servidor; vazia se a linha nunca subiu
--   base        valores daquela versão, em JSON; vazia se a linha nunca subiu
--   deleted_at  quando foi apagada, em milissegundos; vazia na linha viva
--   merged_into linha a que esta se juntou, conservando a própria quantidade.
--               Aponta para quem estava viva na hora. Se essa também se juntar
--               a outra depois, segue-se o caminho: nada é reapontado
--
-- Nome e chave "normalizados" passam pelo `normalize_name` do `grimorio-core`.

CREATE TABLE decks (
  id         TEXT PRIMARY KEY NOT NULL,
  name       TEXT NOT NULL,
  format     TEXT,
  cover_id   TEXT,                       -- impressão escolhida como capa
  is_virtual INTEGER NOT NULL DEFAULT 0 CHECK (is_virtual IN (0, 1)),
  sort_order INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  rev        INTEGER,
  base       TEXT CHECK (base IS NULL OR json_valid(base)),
  deleted_at INTEGER
) STRICT;

CREATE TABLE deck_cards (
  id          TEXT PRIMARY KEY NOT NULL,
  deck_id     TEXT NOT NULL REFERENCES decks (id),
  zone        TEXT NOT NULL
    CHECK (zone IN ('main', 'side', 'maybe', 'commander', 'companion')),
  printing_id TEXT,                      -- vazia na carta pendente
  oracle_id   TEXT,
  name        TEXT NOT NULL,             -- como o usuário vê
  name_norm   TEXT NOT NULL,
  finish      TEXT NOT NULL CHECK (finish IN ('nonfoil', 'foil', 'etched')),
  proxy       INTEGER NOT NULL CHECK (proxy IN (0, 1)),
  quantity    INTEGER NOT NULL CHECK (quantity BETWEEN 0 AND 4294967295),
  tags        TEXT                       -- lista JSON; vazia (NULL) vale a automática
    CHECK (tags IS NULL OR CASE WHEN json_valid(tags) THEN json_type(tags) = 'array' ELSE 0 END),
  added_at    INTEGER NOT NULL,
  rev         INTEGER,
  base        TEXT CHECK (base IS NULL OR json_valid(base)),
  deleted_at  INTEGER,
  merged_into TEXT REFERENCES deck_cards (id),
  CHECK (quantity > 0 OR deleted_at IS NOT NULL),
  CHECK (merged_into IS NULL OR (deleted_at IS NOT NULL AND merged_into <> id))
) STRICT;

-- Quando duas linhas são a mesma (ADR 0007). Serve também para achar as cartas
-- de um deck.
CREATE UNIQUE INDEX deck_cards_identity ON deck_cards
  (deck_id, zone, COALESCE(printing_id, 'nome:' || name_norm), finish, proxy)
  WHERE deleted_at IS NULL;

-- Para a chave de `merged_into`, na limpeza e na junção.
CREATE INDEX deck_cards_merged ON deck_cards (merged_into) WHERE merged_into IS NOT NULL;

-- Para levar às linhas a mudança de uma impressão.
CREATE INDEX deck_cards_printing ON deck_cards (printing_id) WHERE deleted_at IS NULL;

-- Nomes por que uma linha do deck achou a carta dela numa importação, e que as
-- impressões não trazem, ou trazem sem dizer que valem mais que a face de outra
-- carta. Ficam depois que a linha sai, para a mesma lista dar o mesmo resultado, e
-- só valem nas importações deste deck.
CREATE TABLE deck_names (
  id         TEXT PRIMARY KEY NOT NULL,
  deck_id    TEXT NOT NULL REFERENCES decks (id),
  name       TEXT NOT NULL,              -- normalizado, inteiro ou uma face
  is_face    INTEGER NOT NULL CHECK (is_face IN (0, 1)),
  oracle_id  TEXT NOT NULL,
  rev        INTEGER,
  base       TEXT CHECK (base IS NULL OR json_valid(base)),
  deleted_at INTEGER
) STRICT;

CREATE UNIQUE INDEX deck_names_identity ON deck_names (deck_id, name, is_face, oracle_id)
  WHERE deleted_at IS NULL;

CREATE TABLE locations (
  id         TEXT PRIMARY KEY NOT NULL,
  name       TEXT NOT NULL,
  name_norm  TEXT NOT NULL,
  cover_id   TEXT,
  sort_order INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  rev        INTEGER,
  base       TEXT CHECK (base IS NULL OR json_valid(base)),
  deleted_at INTEGER
) STRICT;

CREATE UNIQUE INDEX locations_name ON locations (name_norm) WHERE deleted_at IS NULL;

CREATE TABLE collection (
  id          TEXT PRIMARY KEY NOT NULL,
  location_id TEXT REFERENCES locations (id),
  printing_id TEXT,
  oracle_id   TEXT,
  name        TEXT NOT NULL,
  name_norm   TEXT NOT NULL,
  finish      TEXT NOT NULL CHECK (finish IN ('nonfoil', 'foil', 'etched')),
  condition   TEXT NOT NULL CHECK (condition IN ('NM', 'SP', 'MP', 'HP', 'DMG')),
  proxy       INTEGER NOT NULL CHECK (proxy IN (0, 1)),
  quantity    INTEGER NOT NULL CHECK (quantity BETWEEN 0 AND 4294967295),
  for_trade   INTEGER NOT NULL DEFAULT 0 CHECK (for_trade IN (0, 1)),
  tags        TEXT                       -- lista JSON; vazia (NULL) vale a automática
    CHECK (tags IS NULL OR CASE WHEN json_valid(tags) THEN json_type(tags) = 'array' ELSE 0 END),
  added_at    INTEGER NOT NULL,
  rev         INTEGER,
  base        TEXT CHECK (base IS NULL OR json_valid(base)),
  deleted_at  INTEGER,
  merged_into TEXT REFERENCES collection (id),
  CHECK (quantity > 0 OR deleted_at IS NOT NULL),
  CHECK (merged_into IS NULL OR (deleted_at IS NOT NULL AND merged_into <> id))
) STRICT;

CREATE UNIQUE INDEX collection_identity ON collection
  (COALESCE(printing_id, 'nome:' || name_norm), finish, condition, proxy,
   COALESCE(location_id, ''), for_trade)
  WHERE deleted_at IS NULL;

CREATE INDEX collection_merged ON collection (merged_into) WHERE merged_into IS NOT NULL;

CREATE INDEX collection_printing ON collection (printing_id) WHERE deleted_at IS NULL;

-- Com tudo o que as contagens leem, para não passar pela tabela.
CREATE INDEX collection_location ON collection
  (location_id, oracle_id, name_norm, proxy, quantity, printing_id, deleted_at)
  WHERE deleted_at IS NULL;

-- Cartas usadas em múltiplos decks: quantas cópias reais o usuário diz ter.
CREATE TABLE shared_cards (
  id         TEXT PRIMARY KEY NOT NULL,
  oracle_id  TEXT,                       -- vazia se a carta só tem nome
  name       TEXT NOT NULL,
  name_norm  TEXT NOT NULL,
  quantity   INTEGER NOT NULL CHECK (quantity BETWEEN 0 AND 4294967295),
  rev        INTEGER,
  base       TEXT CHECK (base IS NULL OR json_valid(base)),
  deleted_at INTEGER
) STRICT;

CREATE UNIQUE INDEX shared_cards_identity ON shared_cards
  (COALESCE(oracle_id, 'nome:' || name_norm))
  WHERE deleted_at IS NULL;

-- Importações que já entraram, para a repetida não somar de novo. Só deste
-- aparelho, por 30 dias.
CREATE TABLE imports (
  id      TEXT PRIMARY KEY NOT NULL,
  list    INTEGER NOT NULL,              -- resumo da lista, para reconhecer outra
  lines   TEXT NOT NULL CHECK (json_valid(lines)),  -- o que houve com cada linha
  done_at INTEGER NOT NULL
) STRICT;

CREATE TABLE custom_tags (
  id         TEXT PRIMARY KEY NOT NULL,
  tag_key    TEXT NOT NULL,              -- o que fica gravado nas cartas
  label      TEXT NOT NULL,
  color      TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  rev        INTEGER,
  base       TEXT CHECK (base IS NULL OR json_valid(base)),
  deleted_at INTEGER
) STRICT;

CREATE UNIQUE INDEX custom_tags_key ON custom_tags (tag_key) WHERE deleted_at IS NULL;

-- Dados das cartas, refeitos a partir do Scryfall. Não sincroniza, e por isso
-- nenhuma tabela do usuário a referencia: a linha do deck pode chegar antes.
CREATE TABLE printings (
  id               TEXT PRIMARY KEY NOT NULL,
  oracle_id        TEXT NOT NULL,
  set_code         TEXT NOT NULL,
  collector_number TEXT NOT NULL,
  lang             TEXT NOT NULL,
  name             TEXT NOT NULL,
  printed_name     TEXT,
  type_line        TEXT NOT NULL,
  oracle_text      TEXT NOT NULL,
  mana_cost        TEXT NOT NULL,
  mana_value       REAL NOT NULL,
  colors           TEXT NOT NULL,        -- letras WUBRG
  color_identity   TEXT NOT NULL,
  layout           TEXT NOT NULL,
  has_back         INTEGER NOT NULL CHECK (has_back IN (0, 1))
) STRICT, WITHOUT ROWID;

-- Os nomes das impressões, normalizados, para achar a carta de uma linha que só
-- tem nome.
CREATE TABLE printing_names (
  name        TEXT NOT NULL,             -- em inglês ou impresso, inteiro ou uma face
  is_face     INTEGER NOT NULL CHECK (is_face IN (0, 1)),
  printing_id TEXT NOT NULL REFERENCES printings (id) ON DELETE CASCADE,
  PRIMARY KEY (name, is_face, printing_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX printing_names_printing ON printing_names (printing_id);
