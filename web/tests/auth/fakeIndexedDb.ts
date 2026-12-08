/**
 * Enough of IndexedDB for the lock-screen device key: one database,
 * object stores created during upgrade, and get/put/delete.
 */

type Store = Map<IDBValidKey, unknown>

interface FakeDb {
  stores: Map<string, Store>
  version: number
}

export function installFakeIndexedDb(): void {
  const databases = new Map<string, FakeDb>()

  const indexedDB = {
    open(name: string, version = 1) {
      const request: IDBOpenDBRequest = {} as IDBOpenDBRequest
      queueMicrotask(() => {
        let record = databases.get(name)
        const upgrade = !record || record.version < version
        if (!record) {
          record = { stores: new Map(), version }
          databases.set(name, record)
        }
        const database = makeDatabase(record)
        request.result = database
        if (upgrade) {
          record.version = version
          request.onupgradeneeded?.call(request, { target: request } as IDBVersionChangeEvent)
        }
        request.onsuccess?.call(request, { target: request } as Event)
      })
      return request
    }
  }

  Object.defineProperty(globalThis, 'indexedDB', {
    configurable: true,
    writable: true,
    value: indexedDB
  })
}

export function removeFakeIndexedDb(): void {
  Object.defineProperty(globalThis, 'indexedDB', {
    configurable: true,
    writable: true,
    value: undefined
  })
}

function makeDatabase(record: FakeDb): IDBDatabase {
  return {
    objectStoreNames: {
      contains: (name: string) => record.stores.has(name)
    },
    createObjectStore(name: string) {
      record.stores.set(name, new Map())
    },
    transaction(name: string) {
      const store = record.stores.get(name)
      if (!store) {
        throw new Error(`missing store ${name}`)
      }
      return {
        objectStore() {
          return {
            get: (key: IDBValidKey) => done(store.get(key)),
            put: (value: unknown, key: IDBValidKey) => {
              store.set(key, value)
              return done(key)
            },
            delete: (key: IDBValidKey) => {
              store.delete(key)
              return done(undefined)
            }
          }
        }
      }
    },
    close() {}
  } as unknown as IDBDatabase
}

function done(result: unknown): IDBRequest {
  const request = { result } as IDBRequest
  queueMicrotask(() => {
    request.onsuccess?.call(request, { target: request } as Event)
  })
  return request
}
