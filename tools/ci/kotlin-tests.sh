#!/usr/bin/env bash
# Os testes em Kotlin do aplicativo, sem Android nem emulador. Vem depois da montagem do APK, que
# gera o projeto do Gradle.
#
# Uso: tools/ci/kotlin-tests.sh <registro>
set -euo pipefail

log=$1
app=$(cd "$(dirname "$0")/../../crates/grimorio-app/gen/android/app" && pwd)
results=$app/build/test-results/testArm64DebugUnitTest
rm -rf "$results"

# O Maven Central às vezes recusa as máquinas do CI. Só essa falha tenta de novo.
for wait in 30 90 0; do
  # Só o debug tem testes, e o do arm64 basta: o Kotlin é o mesmo nos dois.
  if (cd "$app/.." && ./gradlew --console=plain :app:testArm64DebugUnitTest) 2>&1 | tee "$log"; then
    passed=true
    break
  fi
  grep -q 'Received status code 429' "$log" || break
  sleep $wait
done

# O Gradle também fica verde sem achar teste nenhum.
written=$(grep -rhE '^[[:space:]]*@Test\b' "$app/src/test" | wc -l)
ran=$(cat "$results"/*.xml 2> /dev/null | grep -c '<testcase ' || true)
bad=$(cat "$results"/*.xml 2> /dev/null | grep -cE '<(failure|skipped)' || true)
[ "${passed:-}" = true ] || { echo "::error::Os testes em Kotlin falharam: rodaram $ran, e $bad não passaram"; exit 1; }
[ "$written" -gt 0 ] && [ "$ran" = "$written" ] && [ "$bad" = 0 ] || {
  echo "::error::Há $written testes em Kotlin escritos, rodaram $ran, e $bad não passaram"
  exit 1
}
echo "$ran testes em Kotlin passaram"
