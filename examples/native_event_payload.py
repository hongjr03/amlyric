"""Parse IPC payloads in memory; never return arbitrary string values or raw XML."""
import base64
import binascii
import json
import plistlib
import xml.etree.ElementTree as ET

ALLOWED={'adamid','songid','playqueueitemid','currenttime','duration','isplaying','ispaused',
         'playrate','targetplayrate','rate','playerid','playerkind','persistentid',
         'storeadamid','catalogid','itemid','queueitemid','playqueueid','playbuttonstate','scrubberstate'}


def summarize_payload(text):
    result={'payload_format':'unknown','fields':{},'shape':[]}
    value=None
    stripped=text.lstrip('\ufeff \r\n\t')
    for encoding,decode in [('base64',lambda:base64.b64decode(stripped,validate=True)),('hex',lambda:bytes.fromhex(stripped))]:
        try:
            decoded=decode()
            if decoded.startswith((b'bplist00',b'<?xml',b'<plist')):
                value=plistlib.loads(decoded);result['payload_format']=encoding+'_plist';break
            if decoded.startswith((b'{',b'[')):
                value=json.loads(decoded);result['payload_format']=encoding+'_json';break
        except (ValueError,binascii.Error,plistlib.InvalidFileException):pass
    if value is not None:
        return summarize_value(value,result)
    try:
        value=json.loads(stripped);result['payload_format']='json'
    except (ValueError,TypeError):
        try:
            value=plistlib.loads(stripped.encode('utf-8'));result['payload_format']='plist'
        except Exception:
            try:
                root=ET.fromstring(stripped)
                result['payload_format']='xml'
                result['xml_tags']=list(dict.fromkeys(node.tag for node in root.iter()))[:32]
                return result
            except ET.ParseError:
                result['starts_with_xml']=stripped.startswith('<')
                result['starts_with_object']=stripped.startswith(('{','('))
                result['ascii_only']=stripped.isascii()
                result['looks_base64']=all(c in 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/=\r\n' for c in stripped)
                result['looks_hex']=all(c in '0123456789abcdefABCDEF \r\n' for c in stripped)
                return result
    return summarize_value(value,result)


def summarize_value(value,result):
    def visit(value,path='',depth=0):
        if depth>8 or len(result['shape'])>=150:return
        if isinstance(value,dict):
            for key,child in list(value.items())[:64]:
                location=f'{path}.{key}' if path else key
                result['shape'].append({'path':location,'type':type(child).__name__})
                normalized=key.lower().replace('_','').replace('-','')
                if normalized in ALLOWED and isinstance(child,(str,int,float,bool)) and len(str(child))<=80:
                    result['fields'][location]=child
                elif isinstance(child,(dict,list)):visit(child,location,depth+1)
        elif isinstance(value,list):
            for i,child in enumerate(value[:8]):visit(child,f'{path}[{i}]',depth+1)
    visit(value)
    return result
