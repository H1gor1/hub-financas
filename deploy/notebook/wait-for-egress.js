const { connect } = require('node:net');
const { execve } = require('node:process');

const [, , command, ...args] = process.argv;

function waitForEgress() {
    const socket = connect({ host: '127.0.0.1', port: 13003 });
    socket.setTimeout(1_000, () => socket.destroy());
    socket.once('close', () => setTimeout(waitForEgress, 1_000));
    socket.on('error', () => socket.destroy());
    socket.once('connect', () => execve('/usr/bin/env', ['env', command, ...args], process.env));
}

waitForEgress();
