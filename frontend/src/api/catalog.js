export const catalogAccept = 'application/json; format=columns'

export function decodeCatalog(data) {
  if (Array.isArray(data)) return data
  const columns = data?.columns
  if (!columns || typeof columns !== 'object' || Array.isArray(columns)) {
    throw new TypeError('Expected catalog columns')
  }
  const fields = Object.keys(columns)
  if (!fields.length) return []
  if (!Array.isArray(columns.id)) throw new TypeError('Missing catalog ids')
  const count = columns.id.length
  const songs = Array.from({ length: count }, () => ({}))
  for (const field of fields) {
    const values = columns[field]
    if (Object.hasOwn(Object.prototype, field) || !Array.isArray(values) || values.length !== count) {
      throw new TypeError('Invalid catalog column')
    }
    for (let i = 0; i < count; i++) songs[i][field] = values[i]
  }
  return songs
}
