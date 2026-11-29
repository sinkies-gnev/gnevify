from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import hashlib, shutil, sys, urllib.request, zipfile
CACHE=Path(sys.argv[1]); BASE="https://dl.google.com/android/repository/"
PACKAGES={'platforms/android-36': ('platform-36_r02.zip', '65878410', '2c1a80dd4d9f7d0e6dd336ec603d9b5c55a6f576'), 'build-tools/36.1.0': ('build-tools_r36.1_windows.zip', '59366211', '95f048ae758dad90617975fe3f787f038b03338c'), 'platform-tools': ('platform-tools_r37.0.3-win.zip', '8188601', '7fea85bc18d0480bc81d3603952d666f49496e5a')}

def digest(p):
    with p.open('rb') as f: return hashlib.file_digest(f,'sha1').hexdigest()

def install(entry):
    dest,(name,size,sha)=entry
    target=CACHE/'sdk'/dest
    target.mkdir(parents=True,exist_ok=True)
    if (target/'.verified-archive').is_file() and (target/'.verified-archive').read_text()==sha: return
    archive=CACHE/'downloads'/name
    archive.parent.mkdir(parents=True,exist_ok=True)
    if not archive.is_file() or archive.stat().st_size!=int(size) or digest(archive)!=sha:
        partial=archive.with_suffix('.partial')
        with urllib.request.urlopen(BASE+name,timeout=45) as r, partial.open('wb') as out:
            shutil.copyfileobj(r,out)
        if partial.stat().st_size!=int(size) or digest(partial)!=sha:
            raise RuntimeError('Official SDK archive checksum or size mismatch: '+name)
        partial.replace(archive)
    with zipfile.ZipFile(archive) as z:
        roots={x.filename.split('/')[0] for x in z.infolist()}
        if len(roots)!=1: raise RuntimeError('Expected a single package root')
        for x in z.infolist():
            path=x.filename.partition('/')[2]
            if not path or x.is_dir(): continue
            out=target/path
            if not out.resolve().is_relative_to(target.resolve()): raise RuntimeError('Invalid ZIP member')
            out.parent.mkdir(parents=True,exist_ok=True)
            with z.open(x) as inp, out.open('wb') as f: shutil.copyfileobj(inp,f)
    (target/'.verified-archive').write_text(sha)
    print('Verified and installed',name,flush=True)

if __name__=='__main__':
    with ThreadPoolExecutor() as pool: list(pool.map(install,PACKAGES.items()))
