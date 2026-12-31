// Signs the release APK with our keystore when ANDROID_KEYSTORE_PATH is set at Gradle time.
// Without it (a local build) the template's debug signing stays.
const { withAppBuildGradle } = require('expo/config-plugins');

const SIGNING = `signingConfigs {
        release {
            if (System.getenv("ANDROID_KEYSTORE_PATH")) {
                storeFile file(System.getenv("ANDROID_KEYSTORE_PATH"))
                storePassword System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias System.getenv("ANDROID_KEY_ALIAS")
                // A PKCS12 keystore has one password for the store and the key.
                keyPassword System.getenv("ANDROID_KEYSTORE_PASSWORD")
            }
        }`;

module.exports = (config) =>
  withAppBuildGradle(config, (mod) => {
    const contents = mod.modResults.contents
      .replace('signingConfigs {', SIGNING)
      .replace(
        /(buildTypes \{[\s\S]*?release \{[^}]*?)signingConfig signingConfigs\.debug/,
        '$1signingConfig System.getenv("ANDROID_KEYSTORE_PATH") ? signingConfigs.release : signingConfigs.debug',
      );
    // A changed Expo template must fail the build, not ship a debug-signed release.
    if (!contents.includes('? signingConfigs.release :'))
      throw new Error('with-release-signing: the build.gradle template changed');
    mod.modResults.contents = contents;
    return mod;
  });
