// Run with Node.js to replace the NON-PRODUCTION fixture. Mirrors WhatsApp-Flows-Tools
// examples/endpoint/nodejs/basic/src/encryption.js from the client side.
const crypto = require('node:crypto')
const fs = require('node:fs')
const {privateKey, publicKey} = crypto.generateKeyPairSync('rsa', {modulusLength:2048})
const b64 = bytes => bytes.toString('base64')
function vector(input, output) {
    const key = crypto.randomBytes(16)
    const iv = crypto.randomBytes(16)
    function encrypt(nonce, value) {
        const cipher = crypto.createCipheriv('aes-128-gcm',key,nonce)
        return b64(Buffer.concat([cipher.update(JSON.stringify(value)),cipher.final(),cipher.getAuthTag()]))
    }
    const wrapped = crypto.publicEncrypt({key:publicKey,oaepHash:'sha256',padding:crypto.constants.RSA_PKCS1_OAEP_PADDING},key)
    return {request:{encrypted_aes_key:b64(wrapped),initial_vector:b64(iv),encrypted_flow_data:encrypt(iv,input)},
        response:encrypt(iv.map(b=>~b),output)}
}
const fixture = {
    test_only_pkcs8:b64(privateKey.export({format:'der',type:'pkcs8'})),
    public_key:publicKey.export({format:'pem',type:'spki'}),
    ping:vector({version:"3.0",action:"ping"},{data:{status:"active"}}),
    init:vector({version:"3.0",action:"INIT",flow_token:"opaque"},{screen:"START",data:{ready:true}}),
    error:vector({version:"3.0",action:"data_exchange",data:{error:"bad"}},{data:{acknowledged:true}}),
    version:vector({version:"9.0",action:"ping"},{}),
}
fs.writeFileSync(__dirname+'/flow-test-only.json', JSON.stringify(fixture,null,2)+'\n')
