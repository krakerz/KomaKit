package rie_zel.komakit.plugin.api.ipc;

import rie_zel.komakit.plugin.api.ipc.IPluginCallback;

interface IKomaKitPluginService {
    int apiVersion();

    String describe();

    oneway void call(String callId, String method, String argsJson, in ParcelFileDescriptor input, IPluginCallback callback);

    oneway void cancel(String callId);
}
