-- O índice de impressões, para a câmera: um arquivo à parte, só de leitura no aparelho.
-- Mudança aqui muda o `PRINTS_FORMAT`.

CREATE TABLE about (
  updated_at TEXT NOT NULL               -- quando o Scryfall gerou os dados
) STRICT;

CREATE TABLE cards (
  id        INTEGER PRIMARY KEY,
  oracle_id BLOB NOT NULL UNIQUE,        -- os 16 bytes do uuid
  has_token INTEGER NOT NULL CHECK (has_token IN (0, 1)),
  -- 1 se há ficha com o nome da carta, em qualquer edição
  name      TEXT NOT NULL                -- em inglês, com as duas faces
) STRICT;

-- Os outros nomes por que a câmera acha a carta, na forma da busca: os impressos, os de sabor e
-- os das faces deles. O inglês e as faces dele saem de `cards.name`.
CREATE TABLE names (
  card  INTEGER NOT NULL REFERENCES cards (id),
  is_pt INTEGER NOT NULL CHECK (is_pt IN (0, 1)),
  name  TEXT NOT NULL,
  PRIMARY KEY (card, is_pt, name)
) STRICT, WITHOUT ROWID;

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
  finishes      INTEGER NOT NULL,        -- 1 comum, 2 foil, 4 gravado, em algum idioma
  -- O que a carta traz impresso, quando não é o código e o número acima.
  footer_set    INTEGER REFERENCES sets (id),
  footer_number TEXT,
  id_en         BLOB,                    -- os 16 bytes do uuid
  id_pt         BLOB,
  has_token     INTEGER NOT NULL CHECK (has_token IN (0, 1)),
  -- 1 se há ficha com o mesmo nome, código e número impressos: a câmera sempre pergunta
  look          INTEGER NOT NULL,
  -- a moldura nos três primeiros bits, a borda nos três seguintes, e depois um bit para arte
  -- inteira, um para showcase e um para arte estendida
  promo         TEXT,                    -- o tipo de promo, com o nome do Scryfall
  PRIMARY KEY (set_id, number),
  CHECK ((footer_set IS NULL) = (footer_number IS NULL))
) STRICT, WITHOUT ROWID;

-- Os acabamentos num idioma, só onde não são os de `prints.finishes`.
CREATE TABLE lang_finishes (
  set_id   INTEGER NOT NULL REFERENCES sets (id),
  number   TEXT NOT NULL,
  lang     INTEGER NOT NULL,             -- o lugar dele em `scan::LANGS`
  finishes INTEGER NOT NULL,
  PRIMARY KEY (set_id, number, lang)
) STRICT, WITHOUT ROWID;

-- O nome que só esta impressão traz: "The Recycler" é a Loxodon Warhammer de uma Secret Lair.
CREATE TABLE titles (
  set_id INTEGER NOT NULL REFERENCES sets (id),
  number TEXT NOT NULL,
  name   TEXT NOT NULL,
  PRIMARY KEY (set_id, number, name)
) STRICT, WITHOUT ROWID;

-- Em que outros idiomas uma impressão antiga, que não diz o idioma no rodapé, traz o mesmo nome que
-- em inglês (`is_pt` 0) ou em português (1). Entrou sem mudar o `PRINTS_FORMAT`: quem é mais velho
-- não a lê, e quem lê aceita o arquivo sem ela.
CREATE TABLE name_langs (
  set_id INTEGER NOT NULL REFERENCES sets (id),
  number TEXT NOT NULL,
  is_pt  INTEGER NOT NULL CHECK (is_pt IN (0, 1)),
  langs  INTEGER NOT NULL,               -- um bit por idioma, como em `prints.langs`
  PRIMARY KEY (set_id, number, is_pt)
) STRICT, WITHOUT ROWID;

CREATE INDEX prints_card ON prints (card);
CREATE INDEX prints_unknown ON prints (card) WHERE kind = 3;
CREATE INDEX prints_footer ON prints (footer_set, footer_number) WHERE footer_set IS NOT NULL;
