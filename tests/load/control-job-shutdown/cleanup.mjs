import assert from 'node:assert/strict'

// This fixture owns only stateless containers. Never detach or delete an
// unexpected mount, even when a shutdown assertion has already failed.
export async function requireStateless(docker, id) {
  const [inspection] = JSON.parse((await docker(['inspect', id])).stdout)
  assert.deepEqual(inspection?.Mounts, [], 'expected a stateless hosted container')
}
