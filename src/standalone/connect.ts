// Outbound-only PeerJS 1.5 raw data channel. No incoming offers, browser,
// remote debugging or extra network port. Link owns framing and heartbeats.
import { randomBytes, randomUUID } from 'node:crypto';
import { EventEmitter } from 'node:events';
import type { DataConnection } from 'peerjs';
import { Internet } from '../main/internet';
import type { InviteKey } from '../main/auth';
import type { NetworkConfig } from '../main/networkConfig';
import { DEFAULT_ICE_SERVERS } from '../renderer/network';
import { PARTS_HINT } from './usage';
import { dial } from '../renderer/dial';
import { Link } from '../renderer/link';
import { sdpFingerprint } from '../shared/protocol';

export function connect(key: InviteKey, network: NetworkConfig, warn: (reason: string) => void) {
  let rtc: typeof globalThis;
  try {
    rtc = require('@roamhq/wrtc');
  } catch {
    throw Error(PARTS_HINT);
  }
  const server = network.peerServer;
  const secure = server?.secure !== false;
  const path = (server?.path ?? '').replace(/^\/+|\/+$/g, '');
  const url = new URL(
    (secure ? 'wss' : 'ws') + '://' + (server?.host ?? '0.peerjs.com') + ':' + (server?.port ?? 443),
  );
  url.pathname = (path ? '/' + path : '') + '/peerjs';
  url.search = new URLSearchParams({
    key: server?.key ?? 'peerjs',
    id: randomUUID(),
    token: randomBytes(16).toString('hex'),
    version: '1.5.5',
  }).toString();
  const nonce = randomBytes(16).toString('hex');
  const fallback = !server && !network.iceServers;
  const connectionId = 'dc_' + randomBytes(12).toString('hex');
  const pc = new rtc.RTCPeerConnection({ iceServers: network.iceServers ?? [...DEFAULT_ICE_SERVERS] });
  const dc = pc.createDataChannel(connectionId, { ordered: true });
  const ws = new WebSocket(url);
  const events = new EventEmitter();
  const pulse = setInterval(() => {
    if (ws.readyState === 1) ws.send('{"type":"HEARTBEAT"}');
  }, 5000);
  let stopped = false,
    ready = false,
    offered = false,
    opening = false;
  function stopSignal() {
    clearInterval(pulse);
    ws.close();
  }
  function close() {
    if (stopped) return;
    stopped = true;
    stopSignal();
    dc.close();
    pc.close();
    events.emit('close');
  }
  const direct = {
    peerConnection: pc,
    dataChannel: dc,
    get open() {
      return dc.readyState === 'open';
    },
    on: events.on.bind(events),
    close,
    send(frame: string) {
      if (dc.readyState !== 'open' || dc.bufferedAmount > 32 * 1024 * 1024) {
        close();
        return;
      }
      try {
        dc.send(frame);
      } catch {
        close();
      }
    },
  } as unknown as DataConnection;
  let internet: Internet | undefined;
  let notify: ((v: { id: string }) => void) | undefined;
  const conn = fallback
    ? dial(direct, 'helper', nonce, {
        listen(cb) {
          notify = cb;
          return () => {
            notify = undefined;
          };
        },
        async start() {
          try {
            const native = require('@number0/iroh');
            internet = new Internet(nonce, (event) => notify?.(event as { id: string }), native);
            void internet.run('helper', key.internetSeed(nonce)).catch(() => internet?.close());
            return true;
          } catch {
            warn('Encrypted fallback unavailable. Still trying a direct connection.');
            return false;
          }
        },
        async write(_, data) {
          internet?.write(data);
        },
        async close() {
          internet?.close();
        },
      })
    : direct;
  const link = new Link(conn);
  const fail = (reason: string) => {
    if (!stopped && !ready) {
      warn(reason);
      link.close();
    }
  };
  function signal(type: string, fields: object) {
    if (ws.readyState === 1)
      ws.send(JSON.stringify({ type, dst: key.peerId, payload: { connectionId, type: 'data', ...fields } }));
  }
  const local: RTCIceCandidate[] = [],
    remote: RTCIceCandidateInit[] = [];
  pc.onicecandidate = ({ candidate }) => {
    if (!candidate || stopped) return;
    if (!offered) local.push(candidate);
    else signal('CANDIDATE', { candidate });
  };
  pc.oniceconnectionstatechange = () => events.emit('iceStateChanged', pc.iceConnectionState);
  dc.onopen = () => {
    ready = true;
    stopSignal();
    events.emit('open');
  };
  dc.onmessage = (e) => events.emit('data', e.data);
  dc.onerror = dc.onclose = close;
  ws.onerror = () => fail('Could not reach the connection service.');
  ws.onclose = () => {
    if (!offered) fail('Signaling stopped before joining.');
  };
  let messages = Promise.resolve(),
    count = 0;
  ws.onmessage = ({ data }) => {
    if (typeof data !== 'string' || data.length > 65536 || ++count > 256)
      return fail('Invalid signaling response.');
    messages = messages
      .then(async () => {
        if (stopped || ready) return;
        const { type, src, payload } = JSON.parse(data);
        if (type === 'OPEN' && !opening) {
          opening = true;
          const sdp = await pc.createOffer();
          await pc.setLocalDescription(sdp);
          signal('OFFER', {
            sdp,
            label: connectionId,
            reliable: true,
            serialization: 'raw',
            metadata: fallback ? { zoop: nonce } : undefined,
          });
          offered = true;
          for (const candidate of local) signal('CANDIDATE', { candidate });
        } else if (type === 'EXPIRE' || (type === 'LEAVE' && src === key.peerId && !pc.remoteDescription)) {
          fail('Invite unavailable. Ask the owner for a fresh invite.');
        } else if (type === 'ERROR' || type === 'ID-TAKEN' || type === 'INVALID-KEY') {
          fail('The connection service refused this request.');
        } else if (src === key.peerId && payload?.connectionId === connectionId && payload.type === 'data') {
          if (type === 'ANSWER' && !pc.remoteDescription && payload.sdp?.type === 'answer') {
            sdpFingerprint(payload.sdp.sdp);
            await pc.setRemoteDescription(payload.sdp);
            for (const c of remote) await pc.addIceCandidate(c);
          } else if (type === 'CANDIDATE' && payload.candidate) {
            if (pc.remoteDescription) await pc.addIceCandidate(payload.candidate);
            else remote.push(payload.candidate);
          }
        }
      })
      .catch(() => fail('Could not negotiate a secure connection.'));
  };
  return link;
}
