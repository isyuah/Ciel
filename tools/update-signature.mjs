// node tools/update-signature.mjs sign|verify <path/to/latest.json>
// The .sig file is a detached Ed25519 signature over the exact published bytes.
import { createPrivateKey, createPublicKey, randomUUID, sign, verify } from 'node:crypto';
import { readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';

const publicKeyFile = new URL('../assets/update-public.pem', import.meta.url);

function releaseKey() {
    const pem = process.env.CIEL_UPDATE_PRIVATE_KEY;
    if (!pem) throw new Error('缺少 CIEL_UPDATE_PRIVATE_KEY。');
    try {
        return createPrivateKey(pem);
    } catch {
        throw new Error('无法解析 CIEL_UPDATE_PRIVATE_KEY，请提供完整的 PKCS#8 PEM。');
    }
}

function checkManifest(bytes) {
    let manifest;
    try {
        manifest = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes));
    } catch {
        throw new Error('更新清单必须是有效的 UTF-8 JSON。');
    }
    if (!manifest || typeof manifest !== 'object' || Array.isArray(manifest)) {
        throw new Error('更新清单必须是 JSON 对象。');
    }
}

function publishSignature(path, signature) {
    const temporary = path + '.' + randomUUID() + '.tmp';
    try {
        writeFileSync(temporary, signature, { flag: 'wx' });
        renameSync(temporary, path);
    } finally {
        rmSync(temporary, { force: true });
    }
}

function main(args) {
    const [command, path] = args;
    if (args.length !== 2 || !['sign', 'verify'].includes(command)) {
        throw new Error('用法：node tools/update-signature.mjs sign|verify <清单路径>');
    }
    const publicKey = createPublicKey(readFileSync(publicKeyFile));
    if (publicKey.asymmetricKeyType !== 'ed25519') {
        throw new Error('assets/update-public.pem 必须是 Ed25519 公钥。');
    }

    const bytes = readFileSync(path);
    const signaturePath = path + '.sig';
    if (command === 'verify') {
        if (!verify(null, bytes, publicKey, readFileSync(signaturePath))) {
            throw new Error('更新清单签名无效。');
        }
        checkManifest(bytes);
        console.log('更新清单验签通过。');
        return;
    }

    checkManifest(bytes);
    const key = releaseKey();
    if (!createPublicKey(key).equals(publicKey)) {
        throw new Error('CIEL_UPDATE_PRIVATE_KEY 与仓库中的更新公钥不匹配。');
    }
    const signature = sign(null, bytes, key);
    if (!verify(null, bytes, publicKey, signature)) {
        throw new Error('更新清单签名复验失败。');
    }
    publishSignature(signaturePath, signature);
    console.log('已生成并验证更新清单签名：' + signaturePath);
}

try {
    main(process.argv.slice(2));
} catch (error) {
    console.error(error.message);
    process.exitCode = 1;
}
