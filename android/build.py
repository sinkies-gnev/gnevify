"""Build a local sideload APK with the official SDK CLI and a JDK (no Gradle)."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import zipfile

ROOT = Path(__file__).resolve().parent
DEFAULT_CACHE = Path(os.environ['LOCALAPPDATA']) / 'GnevifyAndroidBuild'


def run(*args, env=None):
    subprocess.run([str(arg) for arg in args], check=True, cwd=ROOT, env=env)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cache', type=Path, default=DEFAULT_CACHE)
    parser.add_argument('--verify-only', action='store_true')
    parser.add_argument('--tests-only', action='store_true')
    args = parser.parse_args()
    cache = args.cache.resolve()
    sdk = cache / 'sdk'
    build_tools = sdk / 'build-tools' / '36.1.0'
    android_jar = sdk / 'platforms' / 'android-36' / 'android.jar'
    signer = build_tools / 'lib' / 'apksigner.jar'
    dist = ROOT / 'dist'
    apk = dist / 'GNEVIFY.apk'
    java = shutil.which('java')
    javac = shutil.which('javac')
    keytool = shutil.which('keytool')
    if not all((java, javac, keytool)):
        parser.error('A JDK with java, javac and keytool on PATH is required')
    env = dict(os.environ)
    temp = cache / 'tmp'
    temp.mkdir(parents=True, exist_ok=True)
    env.update(TEMP=str(temp), TMP=str(temp))
    work = cache / 'work'
    java_src = ROOT / 'app/src/main/java'
    if not args.verify_only:
        classes = work / 'host-tests'
        classes.mkdir(parents=True, exist_ok=True)
        pkg = 'com/gnevify/app'
        tests = ROOT / 'tests' / pkg
        run(javac, '--release', '8', '-encoding', 'UTF-8', '-Xlint:-options', '-d', classes,
            java_src / pkg / 'WrapperPolicy.java', java_src / pkg / 'WidgetState.java', java_src / pkg / 'VkPlaylistPolicy.java',
            tests / 'WrapperPolicyTest.java', tests / 'WidgetStateTest.java', tests / 'VkPlaylistPolicyTest.java', env=env)
        for test in ('WrapperPolicyTest', 'WidgetStateTest', 'VkPlaylistPolicyTest'):
            run(java, '-cp', classes, 'com.gnevify.app.' + test, env=env)
        if args.tests_only:
            return
    if not (android_jar.is_file() and signer.is_file()):
        run(sys.executable, ROOT / 'provision-sdk.py', cache, env=env)

    if not args.verify_only:
        web = ROOT / 'web'
        if not (web / 'index.html').is_file():
            parser.error('Missing web/index.html. Stage the shared web bundle; no placeholder will be packaged.')
        assets = [p for p in sorted(web.rglob('*')) if p.is_file()]
        for item in assets:
            if item.is_symlink() or not item.resolve().is_relative_to(web.resolve()):
                parser.error('Asset escapes web directory: ' + item.name)
            if any(part.startswith('.') for part in item.relative_to(web).parts):
                parser.error('Remove hidden files or directories from staged web assets')
        build = work / 'apk'
        if build.exists():
            shutil.rmtree(build)
        build.mkdir(parents=True)
        classes = build / 'classes'
        classes.mkdir()
        resources = build / 'resources.zip'
        resources_apk = build / 'resources.apk'
        aligned = build / 'aligned.apk'
        aapt2 = build_tools / 'aapt2.exe'
        zipalign = build_tools / 'zipalign.exe'
        src = ROOT / 'app/src/main'
        run(aapt2, 'compile', '--dir', src / 'res', '-o', resources, env=env)
        generated_src = build / 'generated'
        generated_src.mkdir()
        run(aapt2, 'link', '-o', resources_apk, '-I', android_jar, '--manifest', src / 'AndroidManifest.xml',
            '--java', generated_src, '-A', src / 'assets', resources, env=env)
        run(javac, '-encoding', 'UTF-8', '-source', '8', '-target', '8', '-Xlint:-options',
            '-bootclasspath', os.pathsep.join(map(str, (build_tools / 'core-lambda-stubs.jar', android_jar))),
            '-d', classes, *sorted(java_src.rglob('*.java')), *sorted(generated_src.rglob('*.java')), env=env)
        run(java, '-cp', build_tools / 'lib/d8.jar', 'com.android.tools.r8.D8', '--release', '--min-api', '23',
            '--lib', android_jar, '--output', build, *sorted(classes.rglob('*.class')), env=env)
        with zipfile.ZipFile(resources_apk, 'a', compression=zipfile.ZIP_DEFLATED) as bundle:
            bundle.write(build / 'classes.dex', 'classes.dex')
            for item in assets:
                bundle.write(item, 'assets/web/' + item.relative_to(web).as_posix())
        run(zipalign, '-f', '4', resources_apk, aligned, env=env)
        keystore = cache / 'gnevify-local-debug.p12'
        if not keystore.is_file():
            run(keytool, '-genkeypair', '-keystore', keystore, '-storetype', 'PKCS12',
                '-storepass', 'android', '-keypass', 'android', '-alias', 'androiddebugkey',
                '-keyalg', 'RSA', '-keysize', '2048', '-validity', '10000',
                '-dname', 'CN=Gnevify Local Debug,O=Local Development,C=US', env=env)
        dist.mkdir(exist_ok=True)
        signed = build / 'signed.apk'
        run(java, '-jar', signer, 'sign', '--ks', keystore, '--ks-pass', 'pass:android',
            '--ks-key-alias', 'androiddebugkey', '--out', signed, aligned, env=env)
        verify(signed, java, signer, build_tools, env)
        shutil.copyfile(signed, apk)
    else:
        verify(apk, java, signer, build_tools, env)
    with apk.open('rb') as artifact:
        print(f'{apk}\nSHA-256: {hashlib.file_digest(artifact, "sha256").hexdigest()}', flush=True)


def verify(apk, java, signer, build_tools, env):
    run(build_tools / 'zipalign.exe', '-c', '4', apk, env=env)
    run(java, '-jar', signer, 'verify', '--verbose', '--print-certs', apk, env=env)


if __name__ == '__main__':
    main()
