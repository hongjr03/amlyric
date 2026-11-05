"""Explicit cross-process HWND region experiment; restores cursor, never controls playback.
Run on Windows: python tests/desktop/bubble_region.py
Uses temporary topmost test windows; does not change the running overlay.
"""
import ctypes as C
from ctypes import wintypes as W
import json,subprocess,sys,time,threading,queue,os
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
sys.path.insert(0,str(ROOT/'tests/desktop'))
import drag
u=drag.u;g=C.WinDLL('gdi32');k=C.WinDLL('kernel32')
PROC=C.WINFUNCTYPE(C.c_ssize_t,W.HWND,W.UINT,W.WPARAM,W.LPARAM)
class Class(C.Structure):
 _fields_=[('style',W.UINT),('proc',PROC),('class_extra',C.c_int),('window_extra',C.c_int),('instance',W.HINSTANCE),('icon',W.HICON),('cursor',W.HANDLE),('background',W.HBRUSH),('menu',W.LPCWSTR),('name',W.LPCWSTR)]
u.DefWindowProcW.argtypes=[W.HWND,W.UINT,W.WPARAM,W.LPARAM];u.DefWindowProcW.restype=C.c_ssize_t
u.CreateWindowExW.argtypes=[W.DWORD,W.LPCWSTR,W.LPCWSTR,W.DWORD,C.c_int,C.c_int,C.c_int,C.c_int,W.HWND,W.HMENU,W.HINSTANCE,C.c_void_p];u.CreateWindowExW.restype=W.HWND
u.RegisterClassW.argtypes=[C.POINTER(Class)];u.DestroyWindow.argtypes=[W.HWND];u.PostMessageW.argtypes=[W.HWND,W.UINT,W.WPARAM,W.LPARAM]
u.PeekMessageW.argtypes=[C.POINTER(W.MSG),W.HWND,W.UINT,W.UINT,W.UINT];u.TranslateMessage.argtypes=[C.POINTER(W.MSG)];u.DispatchMessageW.argtypes=[C.POINTER(W.MSG)];u.DispatchMessageW.restype=C.c_ssize_t
u.SetWindowRgn.argtypes=[W.HWND,W.HRGN,W.BOOL];u.SetLayeredWindowAttributes.argtypes=[W.HWND,W.DWORD,W.BYTE,W.DWORD]
u.GetWindowThreadProcessId.argtypes=[W.HWND,C.POINTER(W.DWORD)]
k.GetModuleHandleW.argtypes=[W.LPCWSTR];k.GetModuleHandleW.restype=W.HINSTANCE
g.CreateSolidBrush.argtypes=[W.DWORD];g.CreateSolidBrush.restype=W.HBRUSH
g.CreateRoundRectRgn.argtypes=[C.c_int]*6;g.CreateRoundRectRgn.restype=W.HRGN
g.CombineRgn.argtypes=[W.HRGN,W.HRGN,W.HRGN,C.c_int];g.DeleteObject.argtypes=[W.HGDIOBJ]
owned=[];procedures=[]
def create(name,x,y,width,height,color,on_click,layered=False):
 @PROC
 def proc(hwnd,msg,wp,lp):
  if msg==0x21:return 3
  if msg==0x201:on_click()
  if msg==0x10:u.DestroyWindow(hwnd);return 0
  return u.DefWindowProcW(hwnd,msg,wp,lp)
 procedures.append(proc);instance=k.GetModuleHandleW(None);brush=g.CreateSolidBrush(color);owned.append(brush)
 klass=Class(proc=proc,instance=instance,background=brush,name=name);assert u.RegisterClassW(C.byref(klass))
 ex=0x08000000|0x80|(0x80000 if layered else 0)
 hwnd=u.CreateWindowExW(ex,name,'amlyric region experiment',0x90000000,x,y,width,height,None,None,instance,None);assert hwnd
 if layered:assert u.SetLayeredWindowAttributes(hwnd,0,255,2)
 assert u.SetWindowPos(hwnd,W.HWND(-1),x,y,width,height,0x10)
 return hwnd

def pump(seconds=.1):
 deadline=time.monotonic()+seconds;msg=W.MSG()
 while time.monotonic()<deadline:
  while u.PeekMessageW(C.byref(msg),None,0,0,1):u.TranslateMessage(C.byref(msg));u.DispatchMessageW(C.byref(msg))
  time.sleep(.005)

def run_host(x,y):
 hwnd=create('amlyric-region-host',x-15,y-55,500,390,0xe0cfbb,lambda:print(json.dumps({'click':'backdrop'}),flush=True))
 print(json.dumps({'ready':hwnd,'pid':os.getpid()}),flush=True)
 pump(20)

if '--host' in sys.argv:
 run_host(int(sys.argv[2]),int(sys.argv[3]));sys.exit()
foreground=u.GetForegroundWindow();monitor=drag.Monitor(size=C.sizeof(drag.Monitor));assert u.GetMonitorInfoW(u.MonitorFromWindow(foreground,2),C.byref(monitor))
x,y=monitor.work.left+80,monitor.work.top+110
host=subprocess.Popen([sys.executable,__file__,'--host',str(x),str(y)],stdout=subprocess.PIPE,text=True)
q=queue.Queue()
threading.Thread(target=lambda:[q.put(json.loads(line)) for line in host.stdout],daemon=True).start()
ready=q.get(timeout=5);hwnd=None;cursor=W.POINT();u.GetCursorPos(C.byref(cursor));clicks=[]
try:
 hwnd=create('amlyric-region-overlay',x,y,340,240,0x486947,lambda:clicks.append('overlay'),True)
 regions=[]
 for a,b,c,d,r in [(20,150,84,214,22),(108,101,312,161,22),(108,28,246,82,22)]:regions.append(g.CreateRoundRectRgn(a,b,c+1,d+1,r,r))
 for region in regions[1:]:assert g.CombineRgn(regions[0],regions[0],region,2)!=0;g.DeleteObject(region)
 assert u.SetWindowRgn(hwnd,regions[0],True)
 pump(.2)
 points={'cover':(48,178,hwnd),'bubble':(150,130,hwnd),'between_bubbles':(170,92,ready['ready']),'transparent_corner':(4,4,ready['ready'])}
 hits={}
 for name,(dx,dy,expected) in points.items():
  hit=u.GetAncestor(u.WindowFromPoint(W.POINT(x+dx,y+dy)),2);hits[name]=hit==expected;assert hits[name],name
 for dx,dy in [(170,92),(150,130)]:
  drag.move_to(x+dx,y+dy);pump(.06);drag.button(2);drag.button(4);pump(.12)
 events=[]
 while not q.empty():events.append(q.get_nowait())
 assert any(e.get('click')=='backdrop' for e in events)
 assert clicks==['overlay'],clicks
 assert u.SetWindowPos(hwnd,None,x+72,y-24,0,0,0x1|0x4|0x10)
 pump(.15)
 moved={name:u.GetAncestor(u.WindowFromPoint(W.POINT(x+72+dx,y-24+dy)),2)==expected for name,(dx,dy,expected) in points.items()}
 assert all(moved.values()),moved
 # Remove one bubble from the native region, as an exit animation would do.
 cover_region=g.CreateRoundRectRgn(20,150,85,215,22,22)
 bubble_region=g.CreateRoundRectRgn(108,101,313,162,22,22)
 assert g.CombineRgn(cover_region,cover_region,bubble_region,2)!=0;g.DeleteObject(bubble_region)
 assert u.SetWindowRgn(hwnd,cover_region,True);pump(.1)
 updated={'removed_bubble_now_reaches_backdrop':u.GetAncestor(u.WindowFromPoint(W.POINT(x+72+150,y-24+50)),2)==ready['ready'],
 'remaining_bubble_still_hits_overlay':u.GetAncestor(u.WindowFromPoint(W.POINT(x+72+150,y-24+130)),2)==hwnd}
 assert all(updated.values()),updated
 result={'overlay_pid':os.getpid(),'backdrop_pid':ready['pid'],'different_processes':os.getpid()!=ready['pid'],'shape_hit_tests':hits,'real_blank_click_reached_backdrop':True,'real_bubble_click_reached_overlay':True,'group_move_delta':[72,-24],'shape_after_move':moved,'shape_after_removal':updated,'foreground_unchanged':u.GetForegroundWindow()==foreground,'successful_region_owned_by_windows':True,'playback_controls_sent':False}
 assert result['foreground_unchanged']
 (ROOT/'docs/design/bubbles/windows-region-check.json').write_text(json.dumps(result,indent=2)+'\n')
 print(json.dumps(result))
finally:
 if hwnd:u.DestroyWindow(hwnd)
 host.terminate();host.wait(timeout=5)
 for brush in owned:g.DeleteObject(brush)
 drag.button(4);u.SetCursorPos(cursor.x,cursor.y)
