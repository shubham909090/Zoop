// File copies between the two computers, allowed by the host's Share files switch.
// Agents ask for list, fetch or send. The helper's app turns fetch and send into
// read and write chunks on the wire, so only list, read and write ever reach a host.
export const FILE_CHUNK = 196608;
export const FILE_LIMIT = 1024 * 1024 * 1024;
export type FilesRequest =
  | { op: 'files'; action: 'list'; path?: string }
  | { op: 'files'; action: 'fetch' | 'send'; path: string; to?: string; replace?: true }
  | { op: 'files'; action: 'read'; path: string; offset: number }
  | { op: 'files'; action: 'write'; path?: string; name: string; id: string; offset: number; size: number; sha256: string; data: string; replace?: true };

function path(raw: unknown, field = 'path'): string {
  if (typeof raw !== 'string' || !raw.trim() || raw.length > 4096 || raw.includes('\0'))
    throw Error(`Give ${field} as a file path.`);
  return raw;
}
function offset(raw: unknown, max = FILE_LIMIT): number {
  if (typeof raw !== 'number' || !Number.isInteger(raw) || raw < 0 || raw > max)
    throw Error('Invalid file offset.');
  return raw;
}

export function filesRequest(r: Record<string, unknown>): FilesRequest {
  const replace = r.replace === true ? { replace: true as const } : {};
  switch (r.action) {
    case 'list':
      return r.path === undefined ? { op: 'files', action: 'list' } : { op: 'files', action: 'list', path: path(r.path) };
    case 'fetch':
    case 'send':
      return { op: 'files', action: r.action, path: path(r.path), ...(r.to !== undefined ? { to: path(r.to, 'to') } : {}), ...replace };
    case 'read':
      return { op: 'files', action: 'read', path: path(r.path), offset: offset(r.offset) };
    case 'write': {
      const size = r.size;
      if (typeof size !== 'number' || !Number.isInteger(size) || size < 0 || size > FILE_LIMIT) throw Error('Files up to 1 GB.');
      const name = r.name;
      if (typeof name !== 'string' || !name.trim() || name.length > 255 || /[/\\\p{C}]/u.test(name) || name === '.' || name === '..')
        throw Error('Invalid file name.');
      if (typeof r.id !== 'string' || !/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(r.id)) throw Error('Invalid transfer id.');
      if (typeof r.sha256 !== 'string' || !/^[0-9a-f]{64}$/.test(r.sha256)) throw Error('Invalid checksum.');
      if (typeof r.data !== 'string' || r.data.length > (FILE_CHUNK / 3) * 4 || !/^[A-Za-z0-9+/]*={0,2}$/.test(r.data)) throw Error('Invalid file data.');
      return {
        op: 'files', action: 'write', ...(r.path !== undefined ? { path: path(r.path) } : {}), name, id: r.id,
        offset: offset(r.offset, size), size, sha256: r.sha256, data: r.data, ...replace,
      };
    }
    default:
      throw Error('Use list, fetch or send.');
  }
}
