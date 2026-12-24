import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// Quantas cartas o teste pede em cada condição. Este é o único lugar que diz.
// O CI monta também com -Pcards=8, para o roteiro do emulador não levar uma hora.
val cards = providers.gradleProperty("cards").getOrElse("120")

// Cresce a cada APK que vai ao autor. O CI monta também a seguinte, para provar a troca por cima.
val code = providers.gradleProperty("code").getOrElse("3")

// Uma arquitetura por APK: arm64-v8a é a do celular, x86_64 a do emulador.
val abi = providers.gradleProperty("abi").getOrElse("arm64-v8a")

android {
    namespace = "com.neves.grimorio.prova"
    compileSdk = 37

    defaultConfig {
        // O pacote do Prova Scanner: instala por cima dele, e não encosta no Grimório.
        applicationId = "com.neves.grimorio.prova"
        minSdk = 26
        targetSdk = 37
        versionCode = code.toInt()
        versionName = "captura-$code"
        buildConfigField("int", "CARDS", cards)
        ndk { abiFilters += abi }
    }

    buildFeatures { buildConfig = true }

    // Os testes falham o disco de propósito, sem Android por perto.
    testOptions { unitTests.isReturnDefaultValues = true }

    // O medidor é um programa, e não uma biblioteca: só roda se o Android o tirar do APK.
    packaging { jniLibs.useLegacyPackaging = true }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
}

kotlin { compilerOptions { jvmTarget = JvmTarget.JVM_11 } }

dependencies {
    val camerax = "1.7.0"
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("androidx.camera:camera-core:$camerax")
    implementation("androidx.camera:camera-camera2:$camerax")
    implementation("androidx.camera:camera-lifecycle:$camerax")
    implementation("androidx.camera:camera-view:$camerax")
    // Só para medir o tempo do contorno.
    implementation("org.opencv:opencv:4.14.0")

    testImplementation("junit:junit:4.13.2")
    // O do Android é de mentira fora do aparelho.
    testImplementation("org.json:json:20261213")
}
