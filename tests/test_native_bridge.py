"""Native bridge lifecycle and version gates, using disposable fake objects only."""
import hashlib
import importlib.util
from pathlib import Path
import tempfile
import types
import unittest
from unittest.mock import patch

spec=importlib.util.spec_from_file_location('native_bridge',Path(__file__).resolve().parents[1]/'src/native_bridge.py')
bridge=importlib.util.module_from_spec(spec)
spec.loader.exec_module(bridge)


class Script:
    def __init__(self,path,fail=False):
        self.path=path;self.fail=fail;self.exports_sync=self;self.calls=[]
    def load(self):self.calls.append('load')
    def describe(self):return {'architecture':'x64','module_path':str(self.path)}
    def start(self,include):
        self.calls.append('start')
        if self.fail:raise RuntimeError('private read failed')
        return {'item_present':True,'adam_id':'123','play_queue_item_id':'9'}
    def sample(self,include):self.calls.append('sample');return {'item_present':False}
    def stop(self):self.calls.append('stop')
    def unload(self):self.calls.append('unload')


class Device:
    def __init__(self,script):self.script=script;self.attaches=0;self.detaches=0
    def enumerate_processes(self):return [types.SimpleNamespace(pid=42,name='AppleMusic.exe')]
    def attach(self,pid):self.attaches+=1;return self
    def create_script(self,source):return self.script
    def detach(self):self.detaches+=1


class NativeBridgeTests(unittest.TestCase):
    def exercise(self,expected,fail=False,requests=('sample','sample')):
        with tempfile.TemporaryDirectory() as temp:
            path=Path(temp)/'AMP.Services.dll';path.write_bytes(b'test binary')
            script=Script(path,fail);device=Device(script);frames=[]
            profiles={path.parent.name:expected}
            with patch.object(bridge,'PROFILES',profiles):
                bridge.serve('test source',requests,frames.append,device)
            return script,device,frames
    def test_unknown_hash_never_calls_private_getters_and_blocks_pid(self):
        script,device,frames=self.exercise('not_the_binary_hash')
        self.assertNotIn('start',script.calls)
        self.assertEqual(device.attaches,1)
        self.assertEqual(device.detaches,1)
        self.assertTrue(all(frame['reason']=='unsupported_version' for frame in frames))
    def test_eof_releases_and_detaches_after_valid_observations(self):
        script,device,frames=self.exercise(hashlib.sha256(b'test binary').hexdigest())
        self.assertEqual([f['kind'] for f in frames],['snapshot','snapshot'])
        self.assertEqual(script.calls,['load','start','sample','stop','unload'])
        self.assertEqual(device.detaches,1)
    def test_failed_private_read_is_not_repeated_on_the_same_pid(self):
        script,device,frames=self.exercise(hashlib.sha256(b'test binary').hexdigest(),fail=True)
        self.assertEqual(script.calls.count('start'),1)
        self.assertEqual(device.attaches,1)
        self.assertTrue(all(frame['kind']=='unavailable' for frame in frames))
    def test_stop_releases_before_exit_without_an_extra_sample(self):
        script,device,frames=self.exercise(hashlib.sha256(b'test binary').hexdigest(),requests=('sample','stop','sample'))
        self.assertEqual(len(frames),1)
        self.assertEqual(script.calls[-2:],['stop','unload'])
        self.assertEqual(device.detaches,1)


if __name__=='__main__':unittest.main()
