import { PlaylistService } from './playlist.service';
import { PlaylistItemType } from '../models/playlist-item.model';

describe('PlaylistService binary validation', () => {
  const uuid = '123e4567-e89b-12d3-a456-426614174000';

  function record(id: number, parentId: number, type: PlaylistItemType, itemUuid: string, title: string): Uint8Array {
    const bytes = new Uint8Array(152);
    const view = new DataView(bytes.buffer);
    view.setUint16(0, id, true);
    view.setUint16(2, parentId, true);
    view.setUint16(10, type, true);
    const uuidBytes = new TextEncoder().encode(itemUuid);
    const titleBytes = new TextEncoder().encode(title);
    bytes[20] = uuidBytes.length;
    bytes.set(uuidBytes, 21);
    bytes[85] = titleBytes.length;
    bytes.set(titleBytes, 86);
    return bytes;
  }

  function validPlaylist(): ArrayBuffer {
    const root = record(1, 0, PlaylistItemType.Root, '', 'Root');
    const song = record(2, 1, PlaylistItemType.Song, uuid, 'Song');
    const bytes = new Uint8Array(304);
    bytes.set(root, 0);
    bytes.set(song, 152);
    return bytes.buffer;
  }

  it('reads and writes a compatible playlist.bin without changing its record shape', () => {
    const service = new PlaylistService();
    const items = service.parsePlaylistBin(validPlaylist(), 'workspace');
    const exported = service.exportToBinary(items);

    expect(exported.byteLength).toBe(304);
    expect(new Uint8Array(exported).slice(0, 304)).toEqual(new Uint8Array(validPlaylist()));
  });

  it('rejects malformed lengths, UUIDs and parent references', () => {
    const service = new PlaylistService();
    expect(() => service.parsePlaylistBin(new ArrayBuffer(151), 'workspace')).toThrow();

    const invalidUuid = new Uint8Array(validPlaylist());
    invalidUuid[152 + 21] = 'x'.charCodeAt(0);
    expect(() => service.parsePlaylistBin(invalidUuid.buffer, 'workspace')).toThrow();

    const missingParent = new Uint8Array(validPlaylist());
    new DataView(missingParent.buffer).setUint16(154, 99, true);
    expect(() => service.parsePlaylistBin(missingParent.buffer, 'workspace')).toThrow();
  });
});
