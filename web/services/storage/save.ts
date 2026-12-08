import Api, { ErrorResponse } from '../api'
import * as logger from '!/logger'
import * as cryptfns from '../cryptfns'
import { CHUNK_SIZE_BYTES } from '../constants'
import { uploadChunk } from './upload/sync'
import { evictChunkUrls } from './download/direct'
import * as meta from './meta'
import {
  uploadIntoSharedFolder,
  type UploadIntoSharedFolderArgs
} from '../shares/editable'
import { trustedFingerprintsStore } from '../shares'
import { uuidv4, utcStringFromLocal } from '..'
import { getActivePinia } from 'pinia'

import type { AppFile, KeyPair, CreateFile, FilesStore } from 'types'

export interface ReplaceContentRequest {
  size: number
  chunks: number
  encrypted_name?: string
  encrypted_thumbnail?: string
  search_tokens_root?: string[]
  search_tokens_file?: string[]
  /**
   * Abandon any in-flight pending edit on the server and start fresh.
   * Set when the previous save died mid-way (the user picks "discard"
   * on the conflict prompt). Without this flag, a second save while
   * pending exists returns 409.
   */
  force?: boolean
}

/**
 * Thrown by [[saveFileContent]] when the server returns 409 — another
 * edit is in progress. The caller can re-issue the save with `force =
 * true` to abandon the previous pending and overwrite.
 */
export class SaveConflictError extends Error {
  readonly fileId: string
  readonly originalContent: string

  constructor(fileId: string, originalContent: string) {
    super('another_edit_is_in_progress')
    this.name = 'SaveConflictError'
    this.fileId = fileId
    this.originalContent = originalContent
  }
}

export async function replaceContent(
  fileId: string,
  data: ReplaceContentRequest
): Promise<AppFile> {
  const response = await Api.put<ReplaceContentRequest, AppFile>(
    `/api/storage/${fileId}/content`,
    undefined,
    data
  )

  if (!response?.body?.id) {
    throw new Error('Failed to replace file content')
  }

  // A cached manifest describes the version that was active when it was
  // signed, and those URLs stay valid for days. Left in place, the next
  // download of this file serves the previous version's chunks — or a mix of
  // two versions, which fails to decrypt rather than merely being stale.
  evictChunkUrls(fileId)

  return response.body
}

/**
 * Persist a note's content digest, keyed, along with the tags that make the
 * note findable by pasting that digest into search.
 *
 * Binary uploads get this from the hash worker. A note never goes near one —
 * its bytes are written here — so without this its digest column stays empty
 * and its digest never reaches the index. Keyed before anything touches the
 * wire: the column stores the digest under the file's search key, and the
 * bare digest never leaves this function.
 *
 * A failure here costs digest search on this note, never the save: the bytes
 * are already committed by the time it runs.
 */
async function persistNoteDigest(
  fileId: string,
  contentBytes: Uint8Array,
  fileKey: Uint8Array,
  keypair: KeyPair,
  isOwner: boolean
): Promise<string | undefined> {
  try {
    const bare = cryptfns.sha256.digest(contentBytes)
    const keyed = cryptfns.searchTag(cryptfns.searchFileKey(fileKey), bare)

    const update: meta.KeyedHashesUpdate = {
      sha256: keyed,
      search_tokens_file: [`${keyed}:1`]
    }

    // Only the owner can produce root-scope tags; an editor saving a shared
    // note indexes the digest under the file scope alone.
    if (isOwner) {
      update.search_tokens_root = [
        `${cryptfns.searchTag(cryptfns.searchRootKey(keypair), bare)}:1`
      ]
    }

    await meta.updateHashes(fileId, update)
    return keyed
  } catch (err) {
    logger.error('[save] could not persist the note digest for', fileId, ':', err)
    return undefined
  }
}

/**
 * The open editor holds the row it loaded, and a later download checks that
 * row. The digest has to land on it, not only on the server. The files
 * listing is a separate object when the note was opened from a fetch; refresh
 * it too when that store is already alive. Importing it here would pull the
 * download path back into the save module.
 */
function keepNoteDigest(file: AppFile, keyed: string | undefined) {
  if (!keyed) return
  file.sha256 = keyed

  const pinia = getActivePinia() as { _s?: Map<string, FilesStore> } | undefined
  const files = pinia?._s?.get('files')
  if (!files) return

  try {
    const current = files.getItem(file.id)
    if (!current || current === file || current.sha256 === keyed) return
    files.updateItem({ ...current, sha256: keyed })
  } catch (err) {
    logger.error('[save] could not refresh the stored note digest for', file.id, ':', err)
  }
}

/**
 * Save new content to an existing editable file. The default path
 * surfaces a 409 as [[SaveConflictError]] so the UI can prompt the
 * user; pass `force = true` to bypass.
 */
export async function saveFileContent(
  file: AppFile,
  content: string,
  keypair: KeyPair,
  force = false
): Promise<AppFile> {
  if (!file.key) {
    throw new Error('File key is required to save content')
  }

  // Backend requires size >= 1, so pad empty content with a space
  const safeContent = content || ' '
  const encoder = new TextEncoder()
  const contentBytes = encoder.encode(safeContent)
  const size = contentBytes.length
  const chunkCount = Math.ceil(size / CHUNK_SIZE_BYTES) || 1
  // Body only. The title lives in a different source; sending it here would
  // wipe the name the moment a save follows a rename, and concatenating the
  // two used to leave stale body words in the name source after a rename.
  // An editor who is not the owner can only refresh the file scope.
  const fileTags = cryptfns.searchTags(cryptfns.searchFileKey(file.key), safeContent)
  const rootTags = file.is_owner
    ? cryptfns.searchTags(cryptfns.searchRootKey(keypair), safeContent)
    : undefined

  let updatedFile: AppFile
  try {
    updatedFile = await replaceContent(file.id, {
      size,
      chunks: chunkCount,
      search_tokens_root: rootTags,
      search_tokens_file: fileTags,
      force
    })
  } catch (err) {
    // The server's `Conflict` variant maps to HTTP 409. Repackage so
    // the UI can offer a "discard and overwrite" retry without having
    // to know about ErrorResponse internals.
    if (err instanceof ErrorResponse && err.status === 409) {
      throw new SaveConflictError(file.id, content)
    }
    throw err
  }

  const { token } = await meta.requestTransferToken(file.id, 'upload')
  const api = new Api({ ...new Api().toJson(), jwtToken: token, refreshToken: undefined })

  const uploadFile = {
    ...updatedFile,
    key: file.key,
    name: file.name,
    thumbnail: file.thumbnail,
    file: new File([contentBytes], file.name),
    temporaryId: file.id
  }

  for (let i = 0; i < chunkCount; i++) {
    const start = i * CHUNK_SIZE_BYTES
    const end = Math.min(start + CHUNK_SIZE_BYTES, size)
    const chunkData = contentBytes.slice(start, end)
    await uploadChunk(uploadFile, chunkData, i, 0, api)
  }

  const keyed = await persistNoteDigest(
    file.id,
    contentBytes,
    file.key,
    keypair,
    file.is_owner !== false
  )
  keepNoteDigest(file, keyed)

  return {
    ...updatedFile,
    key: file.key,
    name: file.name,
    thumbnail: file.thumbnail,
    sha256: keyed ?? updatedFile.sha256
  }
}

/**
 * Whether a new file/note created at this parent must take the multi-key
 * shared-folder path instead of the single-owner `POST /api/storage` one.
 * The backend's owner-only check on the regular create rejects every
 * non-owner parent ("parent_directory_not_found"), so any folder the
 * caller doesn't own must route through `uploadIntoSharedFolder` to fan
 * the new file's key out to all current members. Owned folders that have
 * been shared go through the same path so the cascade fires without the
 * owner having to re-upload manually.
 */
export function needsMultikeyCreate(parent: AppFile | null | undefined): boolean {
  if (!parent) return false
  if (parent.mime !== 'dir') return false
  if (parent.is_owner === false) return true
  return parent.members_signed_at != null
}

/**
 * Create a new markdown note with initial heading content,
 * upload it as a single chunk, and return the created file.
 *
 * When `parent` is supplied as an `AppFile` and it's a shared folder, the
 * create routes through the multi-key pipeline so every current member
 * receives an RSA-wrapped copy of the file key. Callers that only have
 * the parent id can pass a string and the helper will fetch the
 * `AppFile` lazily — the round trip is the cost of not threading the
 * full row through every caller.
 */
export async function createNote(
  keypair: KeyPair,
  name: string,
  parent?: AppFile | string | null,
  callerUserId?: string,
  rosterFolderId?: string
): Promise<AppFile> {
  const fileName = name.endsWith('.md') ? name : `${name}.md`

  const initialContent = `# ${fileName.replace(/\.md$/i, '')}\n`
  const contentBytes = new TextEncoder().encode(initialContent)

  let parentFile: AppFile | null = null
  if (parent && typeof parent === 'object') {
    parentFile = parent
  } else if (typeof parent === 'string' && parent) {
    try {
      parentFile = await meta.get(keypair, parent)
    } catch {
      // Caller-passed id might predate a sync — fall through to the
      // regular create path; the server will produce a clearer error if
      // the row truly does not exist.
      parentFile = null
    }
  }

  if (parentFile && (rosterFolderId != null || needsMultikeyCreate(parentFile))) {
    if (!keypair.input || !keypair.publicKey) {
      throw new Error('Cannot create file without an active keypair')
    }
    if (!callerUserId) {
      throw new Error('Cannot create file in a shared folder without caller id')
    }
    return createNoteInSharedFolder({
      keypair,
      callerUserId,
      parent: parentFile,
      fileName,
      contentBytes,
      rosterFolderId
    })
  }

  const createData: CreateFile = {
    name: fileName,
    mime: 'text/markdown',
    editable: true,
    size: contentBytes.length,
    chunks: 1,
    file_id: parentFile?.id ?? (typeof parent === 'string' ? parent : undefined),
    cipher: cryptfns.cipher.defaultCipher(),
    content: initialContent
  }

  const file = await meta.create(keypair, createData)

  const { token } = await meta.requestTransferToken(file.id, 'upload')
  const api = new Api({ ...new Api().toJson(), jwtToken: token, refreshToken: undefined })

  await uploadChunk(
    {
      ...file,
      file: new File([contentBytes], fileName),
      temporaryId: file.id
    },
    contentBytes,
    0,
    0,
    api
  )

  if (file.key) {
    const keyed = await persistNoteDigest(file.id, contentBytes, file.key, keypair, true)
    keepNoteDigest(file, keyed)
  }

  return file
}

async function createNoteInSharedFolder(args: {
  keypair: KeyPair
  callerUserId: string
  parent: AppFile
  fileName: string
  contentBytes: Uint8Array
  rosterFolderId?: string
}): Promise<AppFile> {
  const cipher = cryptfns.cipher.defaultCipher()
  const fileKey = await cryptfns.cipher.generateKey(cipher)
  const fileKeyHex = cryptfns.uint8.toHex(fileKey)
  const encryptedName = await cryptfns.cipher.encryptString(cipher, args.fileName, fileKey)
  const rootKey = cryptfns.searchRootKey(args.keypair)
  const nameHash = cryptfns.searchTag(rootKey, args.fileName)
  const nameIndexed = args.fileName.toLowerCase()
  const body = new TextDecoder().decode(args.contentBytes)
  const newFileId = uuidv4()
  const modified = new Date()

  const uploadArgs: UploadIntoSharedFolderArgs = {
    callerUserId: args.callerUserId,
    callerPrivateKey: args.keypair.input as string,
    callerPublicKey: args.keypair.publicKey as string,
    payload: {
      newFileId,
      parentFileId: args.parent.id,
      fileKeyHex,
      nameHash,
      encryptedName,
      mime: 'text/markdown',
      size: args.contentBytes.length,
      chunks: 1,
      cipher,
      editable: true,
      fileModifiedAt: utcStringFromLocal(modified),
      searchTokensRoot: cryptfns.searchTags(rootKey, nameIndexed),
      searchTokensFile: cryptfns.searchTags(cryptfns.searchFileKey(fileKey), nameIndexed),
      contentTokensRoot: cryptfns.searchTags(rootKey, body),
      contentTokensFile: cryptfns.searchTags(cryptfns.searchFileKey(fileKey), body)
    },
    rosterFolderId: args.rosterFolderId,
    trustedFingerprints: trustedFingerprintsStore(),
    onUnknownMember: async () => true
  }

  await uploadIntoSharedFolder(uploadArgs)

  const { token } = await meta.requestTransferToken(newFileId, 'upload')
  const api = new Api({ ...new Api().toJson(), jwtToken: token, refreshToken: undefined })

  const placeholder = {
    id: newFileId,
    user_id: args.callerUserId,
    is_owner: true,
    name_hash: nameHash,
    mime: 'text/markdown',
    size: args.contentBytes.length,
    chunks: 1,
    file_id: args.parent.id,
    file_modified_at: Math.floor(modified.getTime() / 1000),
    created_at: Math.floor(Date.now() / 1000),
    is_new: true,
    editable: true,
    active_version: 1,
    encrypted_key: '',
    encrypted_name: encryptedName,
    cipher,
    key: fileKey,
    name: args.fileName,
    temporaryId: newFileId
  } as AppFile & { temporaryId: string }

  await uploadChunk(
    {
      ...placeholder,
      file: new File([args.contentBytes], args.fileName)
    },
    args.contentBytes,
    0,
    0,
    api
  )

  // The uploader owns what they created, shared folder or not.
  const keyed = await persistNoteDigest(
    newFileId,
    args.contentBytes,
    fileKey,
    args.keypair,
    true
  )
  const loaded = await meta.get(args.keypair, newFileId)
  keepNoteDigest(loaded, keyed)
  return loaded
}

/**
 * Create a directory inside a shared folder through the multi-key
 * pipeline, so every current member receives an RSA-wrapped copy of the
 * folder key and can decrypt its name. The regular `POST /api/storage`
 * create wraps the key for the creator alone, which leaves the folder
 * invisible to everyone else on the share.
 *
 * `rosterFolderId` points at the folder whose signed member list
 * authorises the fan-out when the direct parent doesn't carry one (a
 * directory created below the share root during a folder upload).
 */
export async function createDirInSharedFolder(
  keypair: KeyPair,
  name: string,
  parent: AppFile,
  callerUserId: string,
  rosterFolderId?: string
): Promise<AppFile> {
  if (!keypair.input || !keypair.publicKey) {
    throw new Error('Cannot create directory without an active keypair')
  }

  const cipher = cryptfns.cipher.defaultCipher()
  const fileKey = await cryptfns.cipher.generateKey(cipher)
  const rootKey = cryptfns.searchRootKey(keypair)
  const indexed = name.toLowerCase()
  const newFileId = uuidv4()

  const uploadArgs: UploadIntoSharedFolderArgs = {
    callerUserId,
    callerPrivateKey: keypair.input,
    callerPublicKey: keypair.publicKey,
    payload: {
      newFileId,
      parentFileId: parent.id,
      fileKeyHex: cryptfns.uint8.toHex(fileKey),
      nameHash: cryptfns.searchTag(rootKey, name),
      encryptedName: await cryptfns.cipher.encryptString(cipher, name, fileKey),
      mime: 'dir',
      chunks: 0,
      cipher,
      fileModifiedAt: utcStringFromLocal(new Date()),
      searchTokensRoot: cryptfns.searchTags(rootKey, indexed),
      searchTokensFile: cryptfns.searchTags(cryptfns.searchFileKey(fileKey), indexed)
    },
    rosterFolderId,
    trustedFingerprints: trustedFingerprintsStore(),
    onUnknownMember: async () => true
  }

  await uploadIntoSharedFolder(uploadArgs)

  return await meta.get(keypair, newFileId)
}
