-- Esquema 5: a impressão só digital, e as que ficaram sem ficha.

-- Só existe nos jogos digitais. Mostra a ficha de quem a tem, e não serve de resposta a uma
-- busca. O que já está guardado veio da busca, que só traz carta de papel.
ALTER TABLE printings ADD COLUMN is_digital INTEGER NOT NULL DEFAULT 0
  CHECK (is_digital IN (0, 1));

-- Só deste aparelho, para não perguntar a cada abertura. Não sincroniza. A linha sai quando a
-- ficha chega por outro caminho.
CREATE TABLE unknown_printings (
  id       TEXT PRIMARY KEY NOT NULL,
  asked_at INTEGER NOT NULL,             -- em milissegundos desde 1970
  reason   TEXT NOT NULL                 -- por que não há ficha; só para diagnóstico
) STRICT, WITHOUT ROWID;
