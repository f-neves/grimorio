-- O índice de nomes: um arquivo à parte, só de leitura no aparelho. Mudança aqui muda o
-- `FORMAT`, e o programa antigo deixa de baixar o arquivo novo. Tabela a mais, que o
-- programa antigo não lê e o novo aceita não achar, não muda.

CREATE TABLE about (
  updated_at TEXT NOT NULL               -- quando o Scryfall gerou os dados
) STRICT;

CREATE TABLE cards (
  id             INTEGER PRIMARY KEY,
  oracle_id      BLOB NOT NULL UNIQUE,   -- os 16 bytes do uuid
  name           TEXT NOT NULL,          -- em inglês, com as duas faces
  type_line      TEXT NOT NULL,
  oracle_text    TEXT NOT NULL,
  mana_cost      TEXT NOT NULL,
  mana_value     REAL NOT NULL,
  colors         TEXT NOT NULL,          -- letras WUBRG
  color_identity TEXT NOT NULL
) STRICT;

-- As que só saíram como teste de jogo: perdem para a comum de mesmo nome.
CREATE TABLE playtest (
  card INTEGER PRIMARY KEY REFERENCES cards (id)
) STRICT;

-- De cada carta, uma impressão por nome que ela mostra: a inglesa, a portuguesa e as de
-- nome de sabor.
CREATE TABLE printings (
  id               INTEGER PRIMARY KEY,
  card             INTEGER NOT NULL REFERENCES cards (id),
  scryfall_id      BLOB NOT NULL,        -- os 16 bytes do uuid
  set_code         TEXT NOT NULL,
  collector_number TEXT NOT NULL,
  lang             TEXT NOT NULL,
  printed_name     TEXT,                 -- vazio quando é o nome em inglês
  layout           TEXT NOT NULL,
  has_back         INTEGER NOT NULL CHECK (has_back IN (0, 1))
) STRICT;

CREATE INDEX printings_card ON printings (card);

-- Normalizados como no banco do usuário, inteiros e por face.
CREATE TABLE names (
  name     TEXT NOT NULL,
  is_face  INTEGER NOT NULL CHECK (is_face IN (0, 1)),
  printing INTEGER NOT NULL REFERENCES printings (id),
  PRIMARY KEY (name, is_face, printing)
) STRICT, WITHOUT ROWID;
