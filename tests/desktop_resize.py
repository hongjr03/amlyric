"""Explicit desktop resize + persistence regression. Restores geometry and cursor."""
import ctypes
from ctypes import wintypes as W
import json
import os
from pathlib import Path
import time
import desktop_drag as drag


def main():
    u=drag.u
    found=[]
    callback=ctypes.WINFUNCTYPE(W.BOOL,W.HWND,W.LPARAM)
    @callback
    def collect(hwnd,_):
        text=ctypes.create_unicode_buffer(256);u.GetWindowTextW(hwnd,text,256)
        if text.value=='amlyric' and u.IsWindowVisible(hwnd):found.append(hwnd)
        return True
    u.EnumWindows(collect,0)
    assert len(found)==1
    hwnd=found[0];original=drag.rect(hwnd);cursor=W.POINT();u.GetCursorPos(ctypes.byref(cursor))
    monitor=drag.Monitor(size=ctypes.sizeof(drag.Monitor))
    assert u.GetMonitorInfoW(u.MonitorFromWindow(hwnd,2),ctypes.byref(monitor))
    width,height=original.right-original.left,original.bottom-original.top
    results=[]
    foreground=u.GetForegroundWindow()
    try:
        u.SetWindowPos(hwnd,None,monitor.work.left+40,monitor.work.top+100,0,0,0x1|0x4|0x10)
        time.sleep(.2)
        for area,dx,dy in [('right',80,0),('bottom',0,60)]:
            before=drag.rect(hwnd)
            x=before.right-12 if area=='right' else (before.left+before.right)//2
            y=(before.top+before.bottom)//2 if area=='right' else before.bottom-12
            drag.move_to(x,y);time.sleep(.15);drag.button(2);time.sleep(.15)
            drag.move_to(x+(4 if dx else 0),y+(4 if dy else 0));time.sleep(.5)
            anchor=W.POINT();u.GetCursorPos(ctypes.byref(anchor));before=drag.rect(hwnd)
            for step in range(1,11):
                drag.move_to(anchor.x+round(dx*step/10),anchor.y+round(dy*step/10));time.sleep(.03)
            drag.button(4);time.sleep(.7);after=drag.rect(hwnd)
            delta=[(after.right-after.left)-(before.right-before.left),(after.bottom-after.top)-(before.bottom-before.top)]
            result={'edge':area,'expected_delta':[dx,dy],'actual_delta':delta,'foreground_unchanged':u.GetForegroundWindow()==foreground}
            results.append(result);print(json.dumps(result),flush=True)
            assert abs(delta[0]-dx)<=3 and abs(delta[1]-dy)<=3,'edge drag did not resize'
            assert result['foreground_unchanged']
        actual=drag.rect(hwnd);scale=u.GetDpiForWindow(hwnd)/96
        config=json.loads((Path(os.environ['LOCALAPPDATA'])/'amlyric/config.json').read_text())
        assert abs(config['width']-(actual.right-actual.left)/scale)<2
        assert abs(config['height']-(actual.bottom-actual.top)/scale)<2
        time.sleep(2)
        later=drag.rect(hwnd)
        assert [later.right-later.left,later.bottom-later.top]==[actual.right-actual.left,actual.bottom-actual.top],'playback changed user dimensions'
        print(json.dumps({'saved_size':[config['width'],config['height']],'dimensions_stayed_fixed':True}),flush=True)
    finally:
        drag.button(4)
        u.SetWindowPos(hwnd,None,original.left,original.top,width,height,0x4|0x10)
        u.SetCursorPos(cursor.x,cursor.y);time.sleep(.7)
    return results

if __name__=='__main__':main()
