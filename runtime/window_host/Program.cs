using System;
using System.IO;
using System.Text.Json;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

sealed class KraitWindow : Form
{
    readonly WebView2 browser = new() { Dock = DockStyle.Fill };
    readonly string appId;

    internal KraitWindow(string name, string id)
    {
        Text = name;
        appId = id;
        ClientSize = new System.Drawing.Size(1000, 660);
        Controls.Add(browser);
    }

    protected override async void OnShown(EventArgs args)
    {
        base.OnShown(args);
        try {
            string folder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Krait", appId, "WebView");
            var env = await CoreWebView2Environment.CreateAsync(null, folder);
            await browser.EnsureCoreWebView2Async(env);
            var web = browser.CoreWebView2;
            web.SetVirtualHostNameToFolderMapping("app.krait.invalid", Path.Combine(AppContext.BaseDirectory, "www"),
                CoreWebView2HostResourceAccessKind.DenyCors);
            web.Settings.AreHostObjectsAllowed = false;
            web.Settings.IsWebMessageEnabled = false;
            web.NewWindowRequested += (_, e) => e.Handled = true;
            web.NavigationStarting += (_, e) => {
                if (!Uri.TryCreate(e.Uri, UriKind.Absolute, out var uri) || uri.Scheme != "https" || uri.Host != "app.krait.invalid")
                    e.Cancel = true;
            };
            browser.Source = new Uri("https://app.krait.invalid/index.html");
        } catch (Exception error) {
            if (IsDisposed || Disposing) return;
            Environment.ExitCode = 1;
            MessageBox.Show(this, error.Message, Text, MessageBoxButtons.OK, MessageBoxIcon.Error);
            Close();
        }
    }
}

static class Program
{
    [STAThread]
    static void Main()
    {
        ApplicationConfiguration.Initialize();
        using var app = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "app.json")));
        Application.Run(new KraitWindow(app.RootElement.GetProperty("name").GetString()!,
                                       app.RootElement.GetProperty("id").GetString()!));
    }
}
