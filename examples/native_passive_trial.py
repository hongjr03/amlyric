"""Bounded passive clock trial with independent before/during/after observations.

Uses playback_health.exe only as an external liveness signal; SMTC is not the
identity/clock source. The agent worker never calls private playback getters.
A watchdog terminates only our worker if it hangs. No playback controls/restarts.
"""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import time
from native_event_payload import summarize_payload


def save_json(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')


def load_lines(path):
    return [json.loads(line) for line in path.read_text(encoding='utf-8').splitlines() if line]


def health(output, samples=25):
    executable = Path(__file__).resolve().parents[1] / 'target/debug/examples/playback_health.exe'
    result = subprocess.run([str(executable), str(samples), '200'], capture_output=True,
                            text=True, encoding='utf-8', timeout=12)
    output.write_text(result.stdout, encoding='utf-8')
    summary=health_summary(load_lines(output))
    summary['observer_exit']=result.returncode
    if result.returncode:summary['observer_failed']=True
    return summary


def health_summary(rows):
    present = [r for r in rows if 'position_ms' in r]
    playing = [r for r in present if r.get('status') == 4]
    identities = {(r.get('title'), r.get('duration_ms')) for r in playing}
    positions = {r.get('position_ms') for r in playing}
    # Detect a stuck publication while playing; this cannot prove acoustic health
    # or prove that closing the UI stops the background agent.
    progress = len(positions) > 1 or len(identities) > 1
    return {'samples':len(rows),'present':len(present),'playing_samples':len(playing),
            'paused_samples':sum(r.get('status')==5 for r in present),
            'progress_observed':progress,'titles':list(dict.fromkeys(r.get('title') for r in present)),
            'first_position_ms':present[0]['position_ms'] if present else None,
            'last_position_ms':present[-1]['position_ms'] if present else None}


def worker(args):
    import frida
    files=(['native_event_capture.js','native_client_event_probe.js'] if args.client_events
           else ['native_clock_capture.js','native_avfoundation_native.js'])
    source = '\n'.join(Path(__file__).with_name(name).read_text(encoding='utf-8') for name in files)
    session, script = None, None
    errors = []
    with (args.output / 'clock.jsonl').open('x', encoding='utf-8') as output:
        def emit(row):
            output.write(json.dumps(row, ensure_ascii=False)+'\n'); output.flush()
        try:
            session = frida.attach(args.agent_pid)
            script = session.create_script(source)
            def message(value, _binary):
                if value.get('type') == 'error': errors.append(value)
                emit({'event':'script_message','message':value})
            script.on('message', message)
            script.load()
            if errors: raise RuntimeError(json.dumps(errors))
            description = script.exports_sync.describe()
            digest = hashlib.sha256(Path(description['module_path']).read_bytes()).hexdigest()
            verified_hashes=({'88bd4325f9b9878d8fd83f14cc3a0ba393ec5e46260dd859768b5807644f5ce4'} if args.client_events else {
                '4da41b3c9c2ceaf2c911bd44a2de0fd02be32a66fc4a23f21bb0cb58d1d5deb6',
                '808509507b6d72d594d9b43e3fd35988116a5aeb3c89423104673b265fb57daa',
            })
            emit({'event':'binary_check','description':description,'sha256':digest,'accepted':digest in verified_hashes})
            if description['architecture']!='x64' or digest not in verified_hashes:
                raise RuntimeError('Unverified AVFoundation ABI')
            emit(script.exports_sync.start())
            for index in range(args.samples):
                sample=script.exports_sync.sample()
                for row in sample.get('records',[]):
                    raw=row.pop('raw_payload',None)
                    if raw is not None:row.update(summarize_payload(raw))
                emit({'host_ns':time.perf_counter_ns(),**sample})
                if index+1<args.samples:time.sleep(.2)
            emit(script.exports_sync.stop())
        finally:
            cleanup_errors=[]
            if script is not None:
                for cleanup in [lambda:script.exports_sync.stop(),script.unload]:
                    try:cleanup()
                    except Exception as error:cleanup_errors.append(str(error))
            if session is not None:
                try:session.detach()
                except Exception as error:cleanup_errors.append(str(error))
            emit({'event':'worker_detached','cleanup_errors':cleanup_errors})
            if cleanup_errors:raise RuntimeError('; '.join(cleanup_errors))
        if errors:raise RuntimeError('Script reported errors')


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--agent-pid',type=int,required=True)
    parser.add_argument('--output',type=Path,required=True)
    parser.add_argument('--samples',type=int,default=40)
    parser.add_argument('--client-events',action='store_true',help='Observe client playback IPC; --agent-pid must then be AppleMusic.exe PID')
    parser.add_argument('--allow-paused',action='store_true',help='Permit a paused baseline; tests state preservation, not advancing playback')
    parser.add_argument('--pause-resume',action='store_true',help='Exercise supported system pause/resume controls during the trial')
    parser.add_argument('--seek-roundtrip',action='store_true',help='Seek forward then restore nearby progress through supported system controls')
    parser.add_argument('--worker',action='store_true',help=argparse.SUPPRESS)
    args=parser.parse_args()
    if not 10<=args.samples<=200:parser.error('samples must be 10..200')
    if args.worker:return worker(args)
    args.output.mkdir(parents=True,exist_ok=False)
    result={'target_pid':args.agent_pid,'mode':'client-ipc' if args.client_events else 'native-passive','before':health(args.output/'before.jsonl')}
    paused_baseline=(args.allow_paused and result['before']['present']>0 and
                     result['before']['paused_samples']==result['before']['present'])
    save_json(args.output/'result.json',result)
    if not result['before']['progress_observed'] and not paused_baseline:
        result['verdict']='inconclusive_baseline_not_advancing';save_json(args.output/'result.json',result)
        print(json.dumps(result,ensure_ascii=False));return
    executable=Path(__file__).resolve().parents[1]/'target/debug/examples/playback_health.exe'
    with (args.output/'during.jsonl').open('w',encoding='utf-8') as during:
        health_command=[str(executable),str(args.samples),'200']
        if args.pause_resume:health_command.append('--pause-resume')
        if args.seek_roundtrip:health_command.append('--seek-roundtrip')
        external=subprocess.Popen(health_command,stdout=during,stderr=subprocess.PIPE,text=True)
        try:
            command=[sys.executable,str(Path(__file__).resolve()),'--worker','--agent-pid',str(args.agent_pid),
                     '--samples',str(args.samples),'--output',str(args.output.resolve())]
            if args.client_events:command.append('--client-events')
            try:
                trial=subprocess.run(command,capture_output=True,text=True,encoding='utf-8',timeout=args.samples*.2+12)
                result['worker_exit']=trial.returncode
                (args.output/'worker-stderr.txt').write_text(trial.stderr,encoding='utf-8')
            except subprocess.TimeoutExpired:
                result['worker_timeout']=True
            external.communicate(timeout=12)
            result['during_observer_exit']=external.returncode
        finally:
            if external.poll() is None:external.kill();external.wait(timeout=3)
    during_rows=load_lines(args.output/'during.jsonl')
    result['during']=health_summary(during_rows)
    result['controls']=[r for r in during_rows if r.get('event')=='public_control']
    result['after']=health(args.output/'after.jsonl')
    clock_path=args.output/'clock.jsonl'
    observations=load_lines(clock_path) if clock_path.exists() else []
    samples=[r for r in observations if r.get('event')=='native_passive_sample']
    result['clock_records']=sum(len(r['records']) for r in samples)
    result['observed_calls']=samples[-1]['observed_calls'] if samples else 0
    result['detach_confirmed']=any(r.get('event')=='worker_detached' and not r['cleanup_errors'] for r in observations)
    worker_ok=(result.get('worker_exit')==0 and result['detach_confirmed'] and
               result.get('during_observer_exit')==0 and result['after'].get('observer_exit')==0)
    if paused_baseline:
        result['liveness_pass']=None
        result['pause_preserved']=(result['during']['present']>0 and result['during']['paused_samples']==result['during']['present'] and
                                  result['after']['paused_samples']==result['after']['present'] and
                                  result['after']['present']>0)
        checks_pass=worker_ok and result['pause_preserved']
        result['verdict']='pass_pause_preserved' if checks_pass else 'fail_pause_preservation'
    else:
        result['liveness_pass']=(worker_ok and result['during']['progress_observed'] and result['after']['progress_observed'])
        checks_pass=result['liveness_pass']
        result['verdict']=('pass_liveness_and_capture' if result['clock_records'] else 'pass_liveness_no_clock_calls') if checks_pass else 'fail_or_inconclusive_liveness'
    save_json(args.output/'result.json',result)
    print(json.dumps(result,ensure_ascii=False,indent=2))
    if not checks_pass:sys.exit(1)


if __name__=='__main__':
    main()
