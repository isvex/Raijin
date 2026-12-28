'use strict';
// Raijin's on-device translation engine page. It runs Mozilla's Bergamot engine (bergamot-translator.js, MPL-2.0) on files
// Raijin downloaded and verified into its local translation folder; it is served only from that folder and posts results
// back to Raijin. Model setup follows Firefox's translations engine worker (MPL-2.0).
(() => {
  const ALIGNMENT = { model: 256, lex: 64, vocab: 64, srcvocab: 64, trgvocab: 64 };
  let bergamot = null, service = null, models = [], loadedKey = '';
  const post = message => chrome.webview.postMessage(message);
  const failure = (id, error) => post({ id, ok: false, error: String((error && error.message) || error).slice(0, 300) });
  async function bytes(name) { const response = await fetch(name); if (!response.ok) throw new Error('Missing translation file'); return response.arrayBuffer(); }
  function initialize(engineFile) {
    return new Promise(async (resolve, reject) => {
      try {
        const wasmBinary = await bytes(engineFile);
        bergamot = loadBergamot({ INITIAL_MEMORY: 41943040, print() {}, printErr() {}, onAbort() { reject(new Error('Translation engine stopped.')); },
          onRuntimeInitialized: async () => { await Promise.resolve(); resolve(); }, wasmBinary });
      } catch (error) { reject(error); }
    });
  }
  function config(options) { let text = '\n'; for (const [key, value] of Object.entries(options)) text += '            ' + key + ': ' + value + '\n'; return text + '            '; }
  async function createModel(pair) {
    const memory = {};
    for (const [kind, file] of Object.entries(pair.files)) {
      const buffer = await bytes(file.path);
      const aligned = new bergamot.AlignedMemory(buffer.byteLength, ALIGNMENT[kind]);
      aligned.getByteArrayView().set(new Uint8Array(buffer)); memory[kind] = aligned;
    }
    const vocabulary = new bergamot.AlignedMemoryList();
    if (memory.vocab) vocabulary.push_back(memory.vocab); else { vocabulary.push_back(memory.srcvocab); vocabulary.push_back(memory.trgvocab); }
    const settings = config({ 'beam-size': '1', normalize: '1.0', 'word-penalty': '0', 'max-length-break': '128', 'mini-batch-words': '1024', workspace: '128',
      'max-length-factor': '2.0', 'skip-cost': 'true', 'cpu-threads': '0', quiet: 'true', 'quiet-translation': 'true',
      'gemm-precision': pair.files.model.name.endsWith('intgemm8.bin') ? 'int8shiftAll' : 'int8shiftAlphaAll', alignment: 'soft' });
    return new bergamot.TranslationModel(pair.from, pair.to, settings, memory.model, memory.lex || null, vocabulary, null);
  }
  window.raijinLoad = async (id, request) => {
    try {
      if (!bergamot) await initialize(request.engine);
      if (loadedKey !== request.key) {
        for (const model of models) model.delete?.();
        models = []; loadedKey = '';
        for (const pair of request.pairs) models.push(await createModel(pair));
        loadedKey = request.key;
      }
      if (!service) service = new bergamot.BlockingService({ cacheSize: 0 });
      post({ id, ok: true });
    } catch (error) { failure(id, error); }
  };
  window.raijinTranslate = (id, texts) => {
    setTimeout(() => {
      let messages, options, responses;
      try {
        messages = new bergamot.VectorString(); options = new bergamot.VectorResponseOptions();
        for (const text of texts) { messages.push_back(text); options.push_back({ qualityScores: false, alignment: false, html: false }); }
        responses = models.length === 1 ? service.translate(models[0], messages, options) : service.translateViaPivoting(models[0], models[1], messages, options);
        const out = []; for (let index = 0; index < responses.size(); index++) out.push(responses.get(index).getTranslatedText());
        post({ id, ok: true, texts: out });
      } catch (error) { failure(id, error); }
      finally { messages?.delete(); options?.delete(); responses?.delete(); }
    }, 0);
  };
  post({ ready: true });
})();
