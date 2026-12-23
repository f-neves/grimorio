-- Esquema 5: as impressões que o Scryfall disse não conhecer.

-- Só deste aparelho, para não perguntar a cada abertura. Não sincroniza. A linha sai quando a
-- ficha chega por outro caminho.
CREATE TABLE unknown_printings (
  id       TEXT PRIMARY KEY NOT NULL,
  asked_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
