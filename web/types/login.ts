export interface Authenticated {
  user: User
  session: Session
}

export interface User {
  id: string
  email: string
  pubkey: string
  fingerprint: string
  encrypted_private_key?: string
  role?: string
  created_at: number
  updated_at: number
  email_verified_at?: number
  secret: boolean
  share_notifications_enabled?: boolean
  security_version?: number
  key_type?: string
  wrapping_pubkey?: string | null
  /**
   * Identity-signed wrapping-key declaration, `v1.<issuedAt>.<wrapAlg>.<signature>`.
   * Absent when this account has not published one.
   */
  wrapping_key_binding?: string | null
}

export interface Session {
  id: string
  user_id: string
  device_id?: string
  ip: string
  refresh: boolean
  user_agent: string
  created_at: number
  updated_at: number
  expires_at: number
}

export interface Credentials {
  email: string
  password: string
  token?: string
  privateKey?: string
  remember?: boolean
  /**
   * Set only after the person confirms the older sign-in method.
   * Never sent to the server.
   */
  allowLegacyPassword?: boolean
}

export interface PrivateKeyLogin {
  privateKey: string
  remember?: boolean
  token?: string
}
