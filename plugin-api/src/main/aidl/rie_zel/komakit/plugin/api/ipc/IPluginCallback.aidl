package rie_zel.komakit.plugin.api.ipc;

oneway interface IPluginCallback {
    void onSuccess(String resultJson, in ParcelFileDescriptor payload);

    void onError(int code, String message);
}
