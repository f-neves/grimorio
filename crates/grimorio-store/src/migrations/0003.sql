-- Esquema 3: a coleção.

-- A marca de troca passa a separar as linhas (ADR 0007).
DROP INDEX collection_identity;

CREATE UNIQUE INDEX collection_identity ON collection
  (COALESCE(printing_id, 'nome:' || name_norm), finish, condition, proxy,
   COALESCE(location_id, ''), for_trade)
  WHERE deleted_at IS NULL;

DROP INDEX collection_location;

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
