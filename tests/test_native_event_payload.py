"""Selected-field decoding for actual hex-encoded binary plist playback IPC."""
import importlib.util
import json
from pathlib import Path
import plistlib
import unittest

spec=importlib.util.spec_from_file_location('native_event_payload',Path(__file__).resolve().parents[1]/'examples/native_event_payload.py')
module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)

class PayloadTests(unittest.TestCase):
    def test_hex_plist_has_time_but_does_not_invent_identity(self):
        payload={'time':{'currentTime':166.239,'duration':209.267},'private':'DO_NOT_EMIT'}
        raw=plistlib.dumps(payload,fmt=plistlib.FMT_BINARY).hex()
        summary=module.summarize_payload(raw)
        self.assertEqual(summary['payload_format'],'hex_plist')
        self.assertEqual(summary['fields'],{'time.currentTime':166.239,'time.duration':209.267})
        self.assertNotIn('DO_NOT_EMIT',json.dumps(summary))
        self.assertNotIn('adamid',json.dumps(summary).lower())
    def test_json_identity_and_time_are_selected_without_other_values(self):
        raw=json.dumps({'nowPlaying':{'adamId':'123','playQueueItemID':9},'time':{'currentTime':2.5},'token':'DO_NOT_EMIT'})
        summary=module.summarize_payload(raw)
        self.assertEqual(summary['fields'],{'nowPlaying.adamId':'123','nowPlaying.playQueueItemID':9,'time.currentTime':2.5})
        self.assertNotIn('DO_NOT_EMIT',json.dumps(summary))
    def test_invalid_or_unrecognized_payload_is_not_dumped(self):
        for raw in ['not a payload','<xml','CAFE00','秘密内容']:
            summary=module.summarize_payload(raw)
            self.assertEqual(summary['payload_format'],'unknown')
            self.assertEqual(summary['fields'],{})
            self.assertNotIn(raw,json.dumps(summary,ensure_ascii=False))

if __name__=='__main__':unittest.main()
