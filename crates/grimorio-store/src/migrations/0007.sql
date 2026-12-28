-- Esquema 7: a leva da câmera. Só deste aparelho: não sincroniza.

CREATE TABLE scan_batches (
  id          TEXT PRIMARY KEY NOT NULL,   -- uuid criado pela tela
  opened_at   INTEGER NOT NULL,
  closed_at   INTEGER,                     -- vazia na leva aberta
  location_id TEXT REFERENCES locations (id),
  defaults    TEXT NOT NULL CHECK (json_valid(defaults))  -- os outros padrões, sem o local
) STRICT;

-- Uma aberta por vez.
CREATE UNIQUE INDEX scan_batches_open ON scan_batches (closed_at IS NULL) WHERE closed_at IS NULL;

CREATE TABLE scan_cards (
  batch_id     TEXT NOT NULL REFERENCES scan_batches (id),
  no           INTEGER NOT NULL,           -- o lugar na leva
  rev          INTEGER NOT NULL,           -- quantas vezes foi gravada
  step         TEXT NOT NULL CHECK (step IN ('ask', 'twin', 'unread', 'same', 'in')),
  name         TEXT,
  reading      TEXT NOT NULL CHECK (json_valid(reading)),
  -- O que se grava na coleção, sem o local, e o que o leitor deu sozinho, que não muda mais.
  entry        TEXT CHECK (entry IS NULL OR json_valid(entry)),
  location_id  TEXT REFERENCES locations (id),
  auto         TEXT CHECK (auto IS NULL OR json_valid(auto)),
  -- Quantas cópias a leva pôs e ainda tem, e em que linha entraram. A linha que se juntou a
  -- outra não é trocada aqui: segue-se o `merged_into` dela.
  copies       INTEGER NOT NULL CHECK (copies BETWEEN 0 AND 4294967295),
  line_id      TEXT REFERENCES collection (id),
  -- Alguém tirou ou separou cópias daquela linha por outro caminho.
  is_disturbed INTEGER NOT NULL DEFAULT 0 CHECK (is_disturbed IN (0, 1)),
  checked_at   INTEGER,
  PRIMARY KEY (batch_id, no),
  CHECK ((copies > 0) = (line_id IS NOT NULL)),
  CHECK (copies = 0 OR (step = 'in' AND entry IS NOT NULL))
) STRICT, WITHOUT ROWID;

CREATE INDEX scan_cards_line ON scan_cards (line_id) WHERE line_id IS NOT NULL;
