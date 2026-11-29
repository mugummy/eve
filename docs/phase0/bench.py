import os, subprocess, time, re, sys, shutil, tempfile, statistics
ROOT=os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
EVE=os.path.join(ROOT, 'target', 'release', 'eve')
CHROME=os.environ.get('CHROME', 'chromium')
PAGES=[('hello (로컬)','file://'+os.path.join(ROOT, 'tests', 'pages', 'hello.html')),('example.com','https://example.com'),('위키백과 문서','https://ko.wikipedia.org/wiki/Rust')]
env=dict(os.environ, XDG_RUNTIME_DIR='/tmp')
def priv(pid):
    try:
        t=open(f'/proc/{pid}/smaps_rollup').read()
    except Exception: return 0
    g=lambda k:int(re.search(k+r':\s+(\d+)',t).group(1)) if re.search(k+r':\s+(\d+)',t) else 0
    return (g('Private_Clean')+g('Private_Dirty'))*1024
def children(pid):
    out=[]
    for d in os.listdir('/proc'):
        if not d.isdigit(): continue
        try: s=open(f'/proc/{d}/stat').read()
        except Exception: continue
        if int(s[s.rfind(')')+2:].split()[1])==pid: out.append(int(d))
    return out
def tree(pid):
    res=[pid]; st=children(pid)
    while st:
        p=st.pop(); res.append(p); st+=children(p)
    return res
def chrome(url):
    d=tempfile.mkdtemp()
    p=subprocess.Popen([CHROME,'--headless=new','--no-sandbox','--no-first-run','--window-size=1280,800',f'--user-data-dir={d}',url],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    time.sleep(10)
    pids=tree(p.pid); tot=sum(priv(x) for x in pids)
    p.kill(); p.wait(); shutil.rmtree(d,ignore_errors=True)
    return tot,len(pids)
def eve(url,single,lean=False):
    a=[EVE,'--measure','--timeout','60']+(['--single-process'] if single else [])+(['--lean'] if lean else [])+[url]
    r=subprocess.run(a,capture_output=True,text=True,env=env)
    m=re.search(r'합계 \(비공유\): ([\d.]+) (MB|GB)\s+· 프로세스 (\d+)개',r.stdout)
    if not m: return None,0
    v=float(m.group(1))*(1024 if m.group(2)=='GB' else 1)
    return v*1024*1024,int(m.group(3))
MB=1024*1024
N=int(sys.argv[1]) if len(sys.argv)>1 else 3
print(f'| 페이지 | Eve 기본 (멀티) | Eve 기본 (단일) | Eve 절약 (멀티) | Eve 절약 (단일) | Chromium (헤드리스) |'); print('|---|---|---|---|---|---|')
for name,url in PAGES:
    row=[name]
    for kind in ('multi','single','lean-multi','lean-single','chrome'):
        vals=[];procs=0;fails=0
        for i in range(N):
            if kind=='chrome': v,c=chrome(url)
            else: v,c=eve(url,kind.endswith('single'),kind.startswith('lean'))
            if v is None: fails+=1; continue
            vals.append(v/MB); procs=c
        if vals: row.append(f'{statistics.median(vals):.0f} MB ({procs}개)'+(f' · 실패 {fails}/{N}' if fails else ''))
        else: row.append(f'실패 {fails}/{N}')
    print('| '+' | '.join(row)+' |',flush=True)
