-- Esquema 4: de onde veio cada linha baixada da conta do site antigo (ADR 0009).

-- Cópia, só neste aparelho, do que veio da conta. Não sincroniza, e sair da conta
-- não a apaga: é ela que diz o que já veio.
CREATE TABLE account_rows (
  account   TEXT NOT NULL,               -- o usuário da conta
  kind      TEXT NOT NULL,               -- a tabela, com o nome dela na conta
  remote_id TEXT NOT NULL,               -- a chave da linha lá
  -- A linha daqui. Vazia se a de lá não pôde entrar; a mesma nas que se somaram.
  local_id  TEXT,
  -- A linha de lá, como veio ao entrar, sem as colunas vazias. É contrato gravado: as
  -- chaves são os nomes das colunas da conta, e mudar uma pede migração. Em `decks`, no
  -- lugar de `notes` fica `notes_sha256`, a soma do texto, que não é guardado.
  value     TEXT NOT NULL CHECK (json_valid(value)),
  PRIMARY KEY (account, kind, remote_id)
) STRICT, WITHOUT ROWID;
