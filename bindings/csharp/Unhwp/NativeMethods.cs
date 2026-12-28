using System;
using System.Reflection;
using System.Runtime.InteropServices;

namespace Unhwp;

/// <summary>
/// P/Invoke declarations for the unhwp native library.
/// </summary>
internal static class NativeMethods
{
    // On Windows, we use unhwp_native.dll to avoid conflict with managed Unhwp.dll
    // On Unix, libunhwp.so/dylib doesn't conflict with Unhwp.dll
    private const string LibraryName = "unhwp";

    static NativeMethods()
    {
        NativeLibrary.SetDllImportResolver(typeof(NativeMethods).Assembly, ResolveDllImport);
    }

    private static IntPtr ResolveDllImport(string libraryName, Assembly assembly, DllImportSearchPath? searchPath)
    {
        if (libraryName != LibraryName)
            return IntPtr.Zero;

        // Try platform-specific names
        string[] namesToTry;
        if (RuntimeInformation.IsOSPlatform(OSPlatform.Windows))
        {
            // On Windows, try unhwp_native.dll first (for test scenarios),
            // then fall back to unhwp.dll (for NuGet package scenarios)
            namesToTry = new[] { "unhwp_native", "unhwp" };
        }
        else
        {
            namesToTry = new[] { "unhwp" };
        }

        foreach (var name in namesToTry)
        {
            if (NativeLibrary.TryLoad(name, assembly, searchPath, out var handle))
                return handle;
        }

        return IntPtr.Zero;
    }

    // JSON format options
    public const int UNHWP_JSON_PRETTY = 0;
    public const int UNHWP_JSON_COMPACT = 1;

    /// <summary>
    /// Get the library version.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_version();

    /// <summary>
    /// Get the last error message.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_last_error();

    /// <summary>
    /// Classify the last error without parsing its message.
    /// </summary>
    /// <remarks>
    /// Returns an <see cref="UnhwpErrorKind"/> value as a raw <c>int</c>, deliberately:
    /// a newer native library may report a number this build does not know, and it has
    /// to survive the trip rather than fail to marshal.
    /// </remarks>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern int unhwp_last_error_kind();

    /// <summary>
    /// Parse a document from a file path.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl, CharSet = CharSet.Ansi)]
    public static extern IntPtr unhwp_parse_file([MarshalAs(UnmanagedType.LPUTF8Str)] string path);

    /// <summary>
    /// Parse a document from a byte buffer.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_parse_bytes(IntPtr data, UIntPtr len);

    /// <summary>
    /// Parse a document from a file path, with parsing options as JSON (null for the defaults).
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_parse_file_with_options(
        [MarshalAs(UnmanagedType.LPUTF8Str)] string path,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string? optionsJson);

    /// <summary>
    /// Parse a document from a byte buffer, with parsing options as JSON (null for the defaults).
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_parse_bytes_with_options(
        IntPtr data,
        UIntPtr len,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string? optionsJson);

    /// <summary>
    /// Free a document handle.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern void unhwp_free_document(IntPtr doc);

    /// <summary>
    /// Convert a document to Markdown, with options as JSON (null for the defaults).
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_to_markdown_with_options(
        IntPtr doc,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string? optionsJson);

    /// <summary>
    /// Convert a document to plain text.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_to_text(IntPtr doc);

    /// <summary>
    /// Convert a document to JSON.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_to_json(IntPtr doc, int format);

    /// <summary>
    /// Get the plain text content of a document.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_plain_text(IntPtr doc);

    /// <summary>
    /// Get the number of sections in a document.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern int unhwp_section_count(IntPtr doc);

    /// <summary>
    /// Get the number of resources in a document.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern int unhwp_resource_count(IntPtr doc);

    /// <summary>
    /// Whether the document is an HWP distribution document: 1 if it is, 0 if not, -1 on error.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern int unhwp_is_distribution(IntPtr doc);

    /// <summary>
    /// Get the document title.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_get_title(IntPtr doc);

    /// <summary>
    /// Get the document author.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_get_author(IntPtr doc);

    /// <summary>
    /// Free a string allocated by the library.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern void unhwp_free_string(IntPtr str);

    /// <summary>
    /// Get every table as delimited text, with its place, as a JSON array.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_tables(IntPtr doc, int tsv);

    /// <summary>
    /// Get what the output leaves out, as a JSON array.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_omissions(IntPtr doc);

    /// <summary>
    /// Get all resource IDs as a JSON array.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern IntPtr unhwp_get_resource_ids(IntPtr doc);

    /// <summary>
    /// Get resource metadata as JSON.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl, CharSet = CharSet.Ansi)]
    public static extern IntPtr unhwp_get_resource_info(
        IntPtr doc,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string resourceId);

    /// <summary>
    /// Get resource binary data.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl, CharSet = CharSet.Ansi)]
    public static extern IntPtr unhwp_get_resource_data(
        IntPtr doc,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string resourceId,
        out UIntPtr outLen);

    /// <summary>
    /// Free binary data allocated by the library.
    /// </summary>
    [DllImport(LibraryName, CallingConvention = CallingConvention.Cdecl)]
    public static extern void unhwp_free_bytes(IntPtr data, UIntPtr len);
}
