"""Inspect installed Apple metadata; does not load DLLs or access a process.

Usage: python examples/inspect_native_metadata.py <Apple Music install directory>
Requires dnfile. Output is JSON with source hashes, interface GUIDs and ABI slots.
"""
import argparse
import hashlib
import json
from pathlib import Path
import uuid
import xml.etree.ElementTree as ET

import dnfile

parser = argparse.ArgumentParser()
parser.add_argument('install', type=Path)
args = parser.parse_args()
targets = {
    'IAMPLibrary', 'IAMPMusicLibrary', 'IPlayer', 'IPlayerStatics', 'IPlayerState',
    'INowPlayingItem', 'IContentDescriptor', 'IContentDescriptorDriven', 'ILyricsInfo',
}
result = {'files': {}, 'interfaces': [], 'packaged_com_servers': [], 'packaged_proxy_stubs': []}
for filename in ['AMP.Core.winmd', 'AMP.Services.winmd', 'AMP.Services.dll', 'AVFoundationCF.dll']:
    path = args.install / filename
    result['files'][filename] = {'size': path.stat().st_size, 'sha256': hashlib.sha256(path.read_bytes()).hexdigest()}
    if path.suffix != '.winmd':
        continue
    pe = dnfile.dnPE(str(path))
    guids = {}
    for attribute in pe.net.mdtables.CustomAttribute:
        parent = attribute.Parent.row
        if hasattr(parent, 'TypeName') and str(parent.TypeName) in targets:
            blob = attribute.Value.value
            if len(blob) == 20 and blob[:2] == b'\x01\x00' and blob[-2:] == b'\x00\x00':
                guids[str(parent.TypeName)] = str(uuid.UUID(bytes_le=blob[2:18]))
    for typedef in pe.net.mdtables.TypeDef:
        name = str(typedef.TypeName)
        if name in targets:
            result['interfaces'].append({
                'name': str(typedef.TypeNamespace) + '.' + name,
                'iid': guids.get(name),
                'declared_methods': [
                    {'iinspectable_slot': index + 6, 'name': str(method.row.Name), 'signature_blob': method.row.Signature.value.hex()}
                    for index, method in enumerate(typedef.MethodList)
                ],
            })
    pe.close()
manifest = ET.parse(args.install / 'AppxManifest.xml')
for element in manifest.iter():
    if element.tag.endswith('}ExeServer'):
        result['packaged_com_servers'].append(ET.tostring(element, encoding='unicode'))
    elif element.tag.endswith('}ProxyStub'):
        result['packaged_proxy_stubs'].append(ET.tostring(element, encoding='unicode'))
print(json.dumps(result, ensure_ascii=False, indent=2))
