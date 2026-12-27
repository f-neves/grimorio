-- O índice de impressões, para a câmera: um arquivo à parte, só de leitura no aparelho.
-- Mudança aqui muda o `PRINTS_FORMAT`.

CREATE TABLE about (
  updated_at TEXT NOT NULL               -- quando o Scryfall gerou os dados
) STRICT;

-- O nome da carta fica no índice de nomes: os dois se encontram pelo `oracle_id`.
CREATE TABLE cards (
  id        INTEGER PRIMARY KEY,
  oracle_id BLOB NOT NULL UNIQUE,        -- os 16 bytes do uuid
  has_token INTEGER NOT NULL CHECK (has_token IN (0, 1))
  -- 1 se há ficha com o nome da carta, em qualquer edição
) STRICT;

CREATE TABLE sets (
  id   INTEGER PRIMARY KEY,
  code TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  printed_total INTEGER                  -- o "269" de "001/269", ou nada: `totals.rs`
) STRICT;

CREATE TABLE prints (
  set_id        INTEGER NOT NULL REFERENCES sets (id),
  number        TEXT NOT NULL,
  card          INTEGER NOT NULL REFERENCES cards (id),
  kind          INTEGER NOT NULL CHECK (kind IN (0, 1, 2, 3)),
  -- 0 comum, também a do campeonato mundial, que traz o rodapé da original; 1 promo, 2 reimpressão com o rodapé da original (The List), 3 o mesmo, sem que se
  -- saiba de qual: conta como possível em todo rodapé da carta
  released_at   INTEGER NOT NULL,        -- AAAAMMDD, ou 0
  langs         INTEGER NOT NULL,        -- um bit por idioma, na ordem de `scan::LANGS`
  finishes      INTEGER NOT NULL,        -- 1 comum, 2 foil, 4 gravado
  -- O que a carta traz impresso, quando não é o código e o número acima.
  footer_set    INTEGER REFERENCES sets (id),
  footer_number TEXT,
  id_en         BLOB,                    -- os 16 bytes do uuid
  id_pt         BLOB,
  has_token     INTEGER NOT NULL CHECK (has_token IN (0, 1)),
  -- 1 se há ficha com o mesmo nome, código e número impressos: a câmera sempre pergunta
  PRIMARY KEY (set_id, number),
  CHECK ((footer_set IS NULL) = (footer_number IS NULL))
) STRICT, WITHOUT ROWID;

-- O nome que só esta impressão traz: "The Recycler" é a Loxodon Warhammer de uma Secret Lair.
CREATE TABLE titles (
  set_id INTEGER NOT NULL REFERENCES sets (id),
  number TEXT NOT NULL,
  name   TEXT NOT NULL,
  PRIMARY KEY (set_id, number, name)
) STRICT, WITHOUT ROWID;

CREATE INDEX prints_card ON prints (card);
CREATE INDEX prints_unknown ON prints (card) WHERE kind = 3;
CREATE INDEX prints_footer ON prints (footer_set, footer_number) WHERE footer_set IS NOT NULL;
