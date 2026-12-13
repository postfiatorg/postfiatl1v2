// One derivation per dedicated module worker. Transfer buffers, don't clone secrets.
import { argon2id } from './noble-argon2id.js';

self.onmessage = ({ data: { password, salt, options } }) => {
  let key;
  try {
    key = argon2id(password, salt, options);
  } finally {
    password.fill(0);
  }
  self.postMessage(key, [key.buffer]);
};
