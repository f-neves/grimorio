-keep class org.opencv.** { *; }

# O ML Kit acha as próprias peças por reflexão. Sem o construtor, o APK de release
# perde o registro e a leitura falha ao abrir.
-keep class * implements com.google.firebase.components.ComponentRegistrar { void <init>(); }
