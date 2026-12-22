#!/usr/bin/env bash
# Monta o OpenCV só com os módulos que o scanner usa e publica num repositório Maven local.
# As classes Java são as do AAR oficial da mesma versão; só as bibliotecas nativas mudam.
# Uso: montar.sh <versão> <pasta do repositório>
set -euo pipefail
version=$1
repo=$2
out="$repo/org/opencv/opencv/$version-min"
[ -f "$out/opencv-$version-min.aar" ] && exit 0

work=$(mktemp -d)
git clone --quiet --depth 1 --branch "$version" https://github.com/opencv/opencv.git "$work/src"
curl -fsSL -o "$work/full.aar" "https://repo1.maven.org/maven2/org/opencv/opencv/$version/opencv-$version.aar"
curl -fsSL -o "$work/full.pom" "https://repo1.maven.org/maven2/org/opencv/opencv/$version/opencv-$version.pom"
mkdir "$work/aar"
unzip -q "$work/full.aar" -d "$work/aar"
rm -r "$work/aar/jni/armeabi-v7a" "$work/aar/jni/x86" "$work/aar/prefab"

llvm="$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64"
for abi in arm64-v8a x86_64; do
  cmake -GNinja -S "$work/src" -B "$work/$abi" \
    -DCMAKE_TOOLCHAIN_FILE="$NDK_HOME/build/cmake/android.toolchain.cmake" \
    -DANDROID_ABI="$abi" -DANDROID_PLATFORM=android-26 -DANDROID_STL=c++_shared \
    -DANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES=ON -DCMAKE_BUILD_TYPE=Release \
    -DBUILD_LIST=core,imgproc,java -DBUILD_JAVA=ON -DBUILD_FAT_JAVA_LIB=ON \
    -DBUILD_ANDROID_PROJECTS=OFF -DANDROID_PROJECTS_BUILD_TYPE=GRADLE \
    -DANDROID_BUILD_BASE_DIR="$work/$abi/gradle" -DANDROID_GRADLE_JAVA_VERSION_INIT=11 -DBUILD_ANDROID_EXAMPLES=OFF -DBUILD_KOTLIN_EXTENSIONS=OFF \
    -DBUILD_TESTS=OFF -DBUILD_PERF_TESTS=OFF -DBUILD_DOCS=OFF \
    -DWITH_OPENCL=OFF -DWITH_IPP=OFF -DWITH_TBB=OFF >"$work/$abi.log" || { tail -60 "$work/$abi.log"; exit 1; }
  grep -A6 "OpenCV modules" "$work/$abi.log"
  ninja -C "$work/$abi" opencv_java >"$work/$abi.log" || { tail -60 "$work/$abi.log"; exit 1; }
  lib=$(find "$work/$abi" -name libopencv_java4.so -print -quit)
  "$llvm/bin/llvm-strip" --strip-unneeded -o "$work/aar/jni/$abi/libopencv_java4.so" "$lib"
  # A libc++ do NDK vem com símbolos de depuração: sem o strip são 8 MB a mais.
  "$llvm/bin/llvm-strip" --strip-unneeded -o "$work/aar/jni/$abi/libc++_shared.so" \
    "$llvm/sysroot/usr/lib/${abi/arm64-v8a/aarch64}-linux-android/libc++_shared.so"
done
ls -l "$work"/aar/jni/*/

mkdir -p "$out"
(cd "$work/aar" && zip -qr "$work/min.aar" .)
sed "s|<version>$version</version>|<version>$version-min</version>|" "$work/full.pom" >"$out/opencv-$version-min.pom"
mv "$work/min.aar" "$out/opencv-$version-min.aar"
